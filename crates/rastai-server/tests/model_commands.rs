//! `model.list`, `model.inspect` and `model.download` (contracts 6.6; M2-19 part A) against the fake Hub
//! (fixtures/hf-server/fake_hub.rs), which the daemon and its embedded node both reach through
//! `DaemonOptions.hf_hub`, and against Hugging Face caches the tests build by hand under the test's folder
//! (`hf.cache_dir`). Nothing here reaches the network.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

// This binary uses only some of the fake's answers.
#[allow(dead_code)]
#[path = "../../../fixtures/hf-server/fake_hub.rs"]
mod fake_hub;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rastai_core::paths::DataPaths;
use rastai_core::principal::owner_principal;
use rastai_formats::safetensors::dtypes::SafetensorsDtype;
use rastai_formats::safetensors::writer::{TensorPlan, plan_safetensors};
use rastai_node::hf_cache::{blob_path, link_snapshot, repo_dir};
use rastai_proto::commands::v1::ExecuteResponse;
use rastai_server::daemon::{DaemonOptions, RunningDaemon};
use rastai_server::server_state::StartJobPause;
use rastai_transport::http_client::HttpTarget;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use common::{
    execute_request, ok_result, options_on_any_port, remove_test_folder, response_codes, run_command,
    start_daemon_in_test, stop_test_daemon, test_paths,
};
use fake_hub::{FakeFile, FakeHub, FakeRepo, GatedAccess};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_COMMIT: &str = "89abcdef0123456789abcdef0123456789abcdef";
const REPOSITORY: &str = "acme/tiny-llama";
const GATED_REPOSITORY: &str = "acme/gated";
const HF_TOKEN: &str = "hf_tokenwithaccess";
const OTHER_TOKEN: &str = "hf_tokenwithoutaccess";
const WAIT_STEP: Duration = Duration::from_millis(50);
const END_WAIT: Duration = Duration::from_secs(30);
/// Two read headers of this length and one unread of the next total past the 256 MiB header budget, each under the
/// reader's 100 MiB.
const READ_HEADER_BYTES: u64 = 80 * 1024 * 1024;
const UNREAD_HEADER_BYTES: u64 = 99 * 1024 * 1024;

// ---- Helpers ----

/// A safetensors file of F32 tensors of these element counts, zero-filled.
fn safetensors_bytes(tensors: &[(&str, u64)]) -> Vec<u8> {
    let plans: Vec<TensorPlan> = tensors
        .iter()
        .map(|(name, elements)| TensorPlan {
            name: (*name).to_string(),
            dtype: SafetensorsDtype::F32,
            shape: vec![*elements],
        })
        .collect();
    let layout = plan_safetensors(&plans, &[]).unwrap();
    let data_bytes = layout.entries.iter().map(|entry| entry.end).max().unwrap_or(0);
    let mut bytes = (layout.header_bytes.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(&layout.header_bytes);
    bytes.extend(std::iter::repeat_n(0_u8, usize::try_from(data_bytes).unwrap()));
    bytes
}

fn llama_config() -> Vec<u8> {
    br#"{"model_type": "llama", "hidden_size": 32}"#.to_vec()
}

fn fake_repo(name: &str, gated: Option<GatedAccess>) -> FakeRepo {
    FakeRepo {
        name: name.to_string(),
        commit: COMMIT.to_string(),
        files: vec![
            FakeFile::plain("config.json", llama_config()),
            FakeFile::lfs("model.safetensors", safetensors_bytes(&[("embed", 8), ("head", 4)])),
        ],
        gated,
    }
}

fn cache_folder(paths: &DataPaths) -> PathBuf {
    paths.cache.join("hf-hub")
}

/// A daemon whose cache is under the test's folder and whose Hub is `hub`, with `extra_flags`.
async fn daemon_with_hub(paths: &DataPaths, hub: Option<&FakeHub>, extra_flags: &[&str]) -> RunningDaemon {
    let mut set_flags = vec![format!("hf.cache_dir={}", cache_folder(paths).display())];
    set_flags.extend(extra_flags.iter().map(|flag| (*flag).to_string()));
    let options = DaemonOptions {
        set_flags,
        hf_hub: hub.map(|hub| HttpTarget::LoopbackHttp { port: hub.port() }),
        ..options_on_any_port()
    };
    start_daemon_in_test(paths, &options).await
}

async fn run(running: &RunningDaemon, command_id: &str, arguments: Value, dry_run: bool) -> ExecuteResponse {
    let mut request = execute_request(command_id, &arguments.to_string());
    request.dry_run = dry_run;
    run_command(&running.server, &owner_principal(), request).await
}

/// The job's state and, once it failed, its code.
async fn job_state(running: &RunningDaemon, job_id: &str) -> (String, String) {
    let answer = run(running, "job.get", json!({"job_id": job_id}), false).await;
    let job = &ok_result(&answer)["job"];
    let text = |field: &str| job[field].as_str().unwrap_or_default().to_string();
    (text("state"), text("error_code"))
}

async fn wait_for_job(running: &RunningDaemon, job_id: &str, state: &str) {
    let started = Instant::now();
    loop {
        let (found, error_code) = job_state(running, job_id).await;
        if found == state {
            return;
        }
        assert!(
            !["succeeded", "failed", "cancelled"].contains(&found.as_str()),
            "the job ended {found} ({error_code}), not {state}"
        );
        assert!(started.elapsed() < END_WAIT, "the job didn't become {state}");
        tokio::time::sleep(WAIT_STEP).await;
    }
}

fn listed(answer: &ExecuteResponse) -> Vec<Value> {
    ok_result(answer)["models"].as_array().unwrap().clone()
}

async fn job_count(running: &RunningDaemon) -> usize {
    let jobs = ok_result(&run(running, "job.list", json!({}), false).await);
    jobs["jobs"].as_array().unwrap().len()
}

/// A snapshot of `repository` at `commit` in the cache, its files linked into `blobs/` as the HF tools write them.
fn cached_snapshot(hub_root: &Path, repository: &str, commit: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
    let repository_dir = repo_dir(hub_root, repository);
    for (index, (name, bytes)) in files.iter().enumerate() {
        let blob_name = format!("{}{index}", &commit[..8]);
        let blob = blob_path(&repository_dir, &blob_name);
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, bytes).unwrap();
        link_snapshot(&repository_dir, commit, name, &blob_name).unwrap();
    }
    repository_dir.join("snapshots").join(commit)
}

// ---- model.download ----

// Contracts 6.6 "Dry runs change nothing": the plan comes from one Hub request, and no job, row or folder is made.
#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_plans_from_one_hub_request_and_writes_nothing() {
    let paths = test_paths("model-dry-run");
    let hub = FakeHub::start(vec![fake_repo(REPOSITORY, None)]).await;
    hub.set_license(REPOSITORY, "llama3.2", Some("LICENSE.txt"));
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    let answer = run(&running, "model.download", json!({"model_ref": REPOSITORY}), true).await;
    let plan = ok_result(&answer)["plan"].clone();
    assert_eq!(answer.job_id, "");
    assert_eq!(plan["revision"], COMMIT);
    assert_eq!(plan["files"].as_array().unwrap().len(), 2);
    assert_eq!(plan["size_bytes"], plan["download_bytes"]);
    assert_eq!(plan["license"], "llama3.2");
    assert_eq!(
        plan["license_url"],
        format!("https://huggingface.co/{REPOSITORY}/blob/{COMMIT}/LICENSE.txt")
    );
    assert_eq!(hub.requests().len(), 1, "one Hub request");
    assert_eq!(job_count(&running).await, 0);
    assert!(!cache_folder(&paths).exists(), "nothing written to the cache");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The whole path: the plan, the job on the embedded node from the fake Hub, download.finished into `models`, then
// model.list and model.inspect of what it wrote. A second download of the same commit fetches nothing and keeps
// the hash.
#[tokio::test(flavor = "multi_thread")]
async fn a_download_runs_its_job_and_the_model_is_listed_and_inspected() {
    let paths = test_paths("model-download");
    let hub = FakeHub::start(vec![fake_repo(REPOSITORY, None)]).await;
    hub.set_license(REPOSITORY, "mit", None);
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    let answer = run(&running, "model.download", json!({"model_ref": REPOSITORY}), false).await;
    let plan = ok_result(&answer)["plan"].clone();
    wait_for_job(&running, &answer.job_id, "succeeded").await;

    let model_ref = format!("hf:{REPOSITORY}@{COMMIT}");
    let models = listed(&run(&running, "model.list", json!({}), false).await);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0]["model_ref"], model_ref);
    assert_eq!(models[0]["source"], "hf_cache");
    assert_eq!(models[0]["license"], "mit");
    assert_eq!(models[0]["size_bytes"], plan["size_bytes"]);
    let hash = models[0]["model_hash"].as_str().unwrap().to_string();
    assert!(hash.starts_with("blake3:"), "{hash}");

    let inspected = run(
        &running,
        "model.inspect",
        json!({"model_ref": format!("hf:{REPOSITORY}")}),
        false,
    )
    .await;
    let result = ok_result(&inspected);
    assert_eq!(result["model_ref"], model_ref, "main resolved to its commit");
    assert_eq!(result["family"], "llama");
    assert_eq!(result["model_type"], "llama");
    assert_eq!(result["size_bytes"], 48, "12 F32 elements");
    assert_eq!(result["model_hash"], hash);
    assert_eq!(result["config"]["hidden_size"], 32);
    // From the models row the download wrote (#370 item 6).
    assert_eq!(result["license"], "mit");
    assert_eq!(result["gated"], false);

    let again = run(&running, "model.download", json!({"model_ref": REPOSITORY}), false).await;
    assert_eq!(ok_result(&again)["plan"]["download_bytes"], 0);
    assert_ne!(again.job_id, answer.job_id, "the first job ended, so a new one runs");
    wait_for_job(&running, &again.job_id, "succeeded").await;
    let models = listed(&run(&running, "model.list", json!({}), false).await);
    assert_eq!(models[0]["model_hash"], hash);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 6.6 step 8: while the same download is live, a second request answers its job and starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_request_for_a_live_download_answers_its_job() {
    let paths = test_paths("model-download-twice");
    let hub = FakeHub::start(vec![fake_repo(REPOSITORY, None)]).await;
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    let (reached, reached_here) = oneshot::channel();
    let (resume, resume_here) = oneshot::channel();
    *running.server.start_job_pause.lock().unwrap() = Some(StartJobPause {
        reached,
        resume: resume_here,
    });
    let first = run(&running, "model.download", json!({"model_ref": REPOSITORY}), false).await;
    reached_here.await.unwrap();
    // The launch holds Scheduler.launch_lock at the pause; the second request waits for it, then finds the job live.
    let server = running.server.clone();
    let second = tokio::spawn(async move {
        let request = execute_request("model.download", &json!({"model_ref": REPOSITORY}).to_string());
        run_command(&server, &owner_principal(), request).await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    resume.send(()).unwrap();
    let second = second.await.unwrap();
    assert!(second.ok, "{:?}", second.diagnostics);
    assert_eq!(second.job_id, first.job_id);
    wait_for_job(&running, &first.job_id, "succeeded").await;
    assert_eq!(job_count(&running).await, 1);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Step 7: a gated repository needs the token and an accepted license; a dry run still plans it.
#[tokio::test(flavor = "multi_thread")]
async fn a_gated_download_needs_the_token_and_the_license() {
    let paths = test_paths("model-gated");
    let gate = GatedAccess {
        status: 403,
        granted_token: HF_TOKEN.to_string(),
        resolve_only: true,
    };
    let hub = FakeHub::start(vec![fake_repo(GATED_REPOSITORY, Some(gate))]).await;
    hub.add_account(HF_TOKEN, "granted");
    hub.add_account(OTHER_TOKEN, "not-granted");
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    let arguments = json!({"model_ref": GATED_REPOSITORY});
    let plan = ok_result(&run(&running, "model.download", arguments.clone(), true).await)["plan"].clone();
    assert_eq!(plan["gated"], true);
    assert_eq!(
        plan["license_url"],
        format!("https://huggingface.co/{GATED_REPOSITORY}")
    );
    let no_token = run(&running, "model.download", arguments.clone(), false).await;
    assert_eq!(response_codes(&no_token), ["RRS-N3007"]);

    ok_result(&run(&running, "hf.login", json!({"token": OTHER_TOKEN}), false).await);
    let refused = run(&running, "model.download", arguments.clone(), false).await;
    assert_eq!(response_codes(&refused), ["RRS-N3005"]);
    assert_eq!(refused.diagnostics[0].fix_command_id, "hf.license.check");
    assert_eq!(job_count(&running).await, 0);

    ok_result(&run(&running, "hf.login", json!({"token": HF_TOKEN}), false).await);
    let accepted = run(&running, "model.download", arguments, false).await;
    assert!(accepted.ok, "{:?}", accepted.diagnostics);
    wait_for_job(&running, &accepted.job_id, "succeeded").await;
    let inspected = run(
        &running,
        "model.inspect",
        json!({"model_ref": format!("hf:{GATED_REPOSITORY}")}),
        false,
    )
    .await;
    assert_eq!(
        ok_result(&inspected)["gated"],
        true,
        "from the models row (#370 item 6)"
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Steps 1, 2 and 5: bounds before any request, offline mode with none, a missing repository or file by name.
#[tokio::test(flavor = "multi_thread")]
async fn a_download_is_refused_by_its_arguments_offline_mode_or_a_missing_file() {
    let paths = test_paths("model-refused");
    let hub = FakeHub::start(vec![fake_repo(REPOSITORY, None)]).await;
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    for arguments in [
        json!({"model_ref": "../etc"}),
        json!({"model_ref": REPOSITORY, "revision": "a b"}),
        json!({"model_ref": REPOSITORY, "commit": COMMIT}),
        json!({"model_ref": REPOSITORY, "files": [{"name": "../x"}]}),
    ] {
        let answer = run(&running, "model.download", arguments.clone(), true).await;
        assert_eq!(response_codes(&answer), ["RRS-C0002"], "{arguments}");
    }
    let headers = json!({"model_ref": REPOSITORY, "headers_only": true});
    assert_eq!(
        response_codes(&run(&running, "model.download", headers, true).await),
        ["RRS-N0004"]
    );
    assert!(hub.requests().is_empty(), "no request for refused arguments");
    let missing = json!({"model_ref": REPOSITORY, "files": [{"name": "nope.bin"}]});
    assert_eq!(
        response_codes(&run(&running, "model.download", missing, true).await),
        ["RRS-N3004"]
    );
    let unknown = json!({"model_ref": "acme/unknown"});
    assert_eq!(
        response_codes(&run(&running, "model.download", unknown, true).await),
        ["RRS-N3004"]
    );
    stop_test_daemon(running).await;

    let offline = daemon_with_hub(&paths, Some(&hub), &["hf.offline=true"]).await;
    let before = hub.requests().len();
    let answer = run(&offline, "model.download", json!({"model_ref": REPOSITORY}), true).await;
    assert_eq!(response_codes(&answer), ["RRS-N3006"]);
    assert_eq!(hub.requests().len(), before);
    stop_test_daemon(offline).await;
    remove_test_folder(&paths);
}

// ---- model.list and model.inspect on hand-built caches ----

// model.list: one row per snapshot, by model_ref in byte order, sized by the link rule; an empty cache is no rows.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_the_caches_snapshots_in_order() {
    let paths = test_paths("model-list");
    let running = daemon_with_hub(&paths, None, &[]).await;
    assert!(listed(&run(&running, "model.list", json!({}), false).await).is_empty());
    let root = cache_folder(&paths);
    cached_snapshot(&root, "acme/b", COMMIT, &[("config.json", b"{}".to_vec())]);
    let snapshot = cached_snapshot(&root, "acme/a", OTHER_COMMIT, &[("config.json", b"{12}".to_vec())]);
    cached_snapshot(&root, "acme/a", COMMIT, &[("config.json", b"{1}".to_vec())]);
    // A link out of the cache counts nothing.
    let outside = paths.cache.join("outside.bin");
    std::fs::write(&outside, vec![0_u8; 1000]).unwrap();
    std::os::unix::fs::symlink(&outside, snapshot.join("leak.bin")).unwrap();
    let models = listed(&run(&running, "model.list", json!({}), false).await);
    let refs: Vec<&str> = models
        .iter()
        .map(|model| model["model_ref"].as_str().unwrap())
        .collect();
    assert_eq!(
        refs,
        [
            format!("hf:acme/a@{COMMIT}"),
            format!("hf:acme/a@{OTHER_COMMIT}"),
            format!("hf:acme/b@{COMMIT}")
        ]
    );
    assert_eq!(models[1]["size_bytes"], 4, "the link out of the cache counts 0");
    assert_eq!(models[1]["model_hash"], "", "no index row: not verified");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

/// A snapshot's repository, its files, and the code `model.inspect` answers for it.
type RefusalCase = (&'static str, Vec<(&'static str, Vec<u8>)>, &'static str);

/// The codes `model.inspect` answers for a snapshot of these files.
async fn inspect_codes(
    running: &RunningDaemon,
    paths: &DataPaths,
    repository: &str,
    files: &[(&str, Vec<u8>)],
) -> String {
    cached_snapshot(&cache_folder(paths), repository, COMMIT, files);
    let model_ref = format!("hf:{repository}@{COMMIT}");
    let answer = run(running, "model.inspect", json!({ "model_ref": model_ref }), false).await;
    response_codes(&answer).join(",")
}

// Each refusal of 6.6 `model.inspect` by its code.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_refuses_what_it_cant_read_by_its_code() {
    let paths = test_paths("model-inspect");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let weights = || safetensors_bytes(&[("a", 2)]);
    let bad_ref = run(&running, "model.inspect", json!({"model_ref": "ckpt:abc"}), false).await;
    assert_eq!(response_codes(&bad_ref), ["RRS-C0002"]);
    let absent = run(&running, "model.inspect", json!({"model_ref": "hf:acme/absent"}), false).await;
    assert_eq!(response_codes(&absent), ["RRS-M2001"]);
    let cases: Vec<RefusalCase> = vec![
        ("acme/no-config", vec![("w.safetensors", weights())], "RRS-M1004"),
        (
            "acme/not-object",
            vec![("config.json", b"[1]".to_vec()), ("w.safetensors", weights())],
            "RRS-M1004",
        ),
        (
            "acme/pickle",
            vec![("config.json", llama_config()), ("pytorch_model.bin", vec![0; 8])],
            "RRS-M2005",
        ),
        ("acme/nothing", vec![("config.json", llama_config())], "RRS-M2001"),
        (
            "acme/twice",
            vec![
                ("config.json", llama_config()),
                ("a.safetensors", weights()),
                ("b.safetensors", weights()),
            ],
            "RRS-M2008",
        ),
    ];
    for (repository, files, code) in cases {
        assert_eq!(
            inspect_codes(&running, &paths, repository, &files).await,
            code,
            "{repository}"
        );
    }
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The index's refusals (`RRS-M2007`) and a damaged header, which keeps the reader's own code.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_refuses_a_wrong_index_or_a_damaged_header_by_its_code() {
    let paths = test_paths("model-inspect-index");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let weights = || safetensors_bytes(&[("a", 2)]);
    let index = json!({"weight_map": {"a": "one.safetensors", "b": "two.safetensors"}}).to_string();
    let missing_shard = [
        ("config.json", llama_config()),
        ("model.safetensors.index.json", index.clone().into_bytes()),
        ("one.safetensors", weights()),
    ];
    assert_eq!(
        inspect_codes(&running, &paths, "acme/missing-shard", &missing_shard).await,
        "RRS-M2007"
    );
    let lacking = [
        ("config.json", llama_config()),
        ("model.safetensors.index.json", index.into_bytes()),
        ("one.safetensors", weights()),
        ("two.safetensors", safetensors_bytes(&[("c", 2)])),
    ];
    assert_eq!(
        inspect_codes(&running, &paths, "acme/lacking", &lacking).await,
        "RRS-M2007"
    );
    let damaged = [("config.json", llama_config()), ("w.safetensors", vec![1, 2, 3])];
    assert!(
        inspect_codes(&running, &paths, "acme/damaged", &damaged)
            .await
            .starts_with("RRS-E60")
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// A sharded model by its index, the warning RRS-M1001 for a model type no family claims, a branch by its ref, and a
// config.json that links out of the cache, which is never read.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_reads_a_sharded_model_by_its_index_and_a_branch_by_its_ref() {
    let paths = test_paths("model-inspect-shards");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let index = json!({"weight_map": {"a": "one.safetensors", "b": "two.safetensors", "c": "two.safetensors"}});
    let snapshot = cached_snapshot(
        &cache_folder(&paths),
        "acme/sharded",
        COMMIT,
        &[
            ("config.json", br#"{"model_type": "mistral"}"#.to_vec()),
            ("model.safetensors.index.json", index.to_string().into_bytes()),
            ("one.safetensors", safetensors_bytes(&[("a", 4)])),
            ("two.safetensors", safetensors_bytes(&[("b", 2), ("c", 2)])),
        ],
    );
    let refs = snapshot.parent().unwrap().parent().unwrap().join("refs");
    std::fs::create_dir_all(&refs).unwrap();
    std::fs::write(refs.join("main"), COMMIT).unwrap();
    let answer = run(
        &running,
        "model.inspect",
        json!({"model_ref": "hf:acme/sharded"}),
        false,
    )
    .await;
    let result = ok_result(&answer);
    assert_eq!(result["model_ref"], format!("hf:acme/sharded@{COMMIT}"));
    assert_eq!(result["size_bytes"], 32);
    assert_eq!(result["family"], "");
    assert_eq!(response_codes(&answer), ["RRS-M1001"]);
    let unknown_branch = run(
        &running,
        "model.inspect",
        json!({"model_ref": "hf:acme/sharded@dev"}),
        false,
    )
    .await;
    assert_eq!(response_codes(&unknown_branch), ["RRS-M2001"]);

    let outside = paths.cache.join("outside-config.json");
    std::fs::write(&outside, llama_config()).unwrap();
    std::fs::remove_file(snapshot.join("config.json")).unwrap();
    std::os::unix::fs::symlink(&outside, snapshot.join("config.json")).unwrap();
    let leaked = run(
        &running,
        "model.inspect",
        json!({"model_ref": "hf:acme/sharded"}),
        false,
    )
    .await;
    assert_eq!(response_codes(&leaked), ["RRS-M1004"]);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The header budget (RRS-M2009) counts each file's declared header length before reading it: two valid headers of
// 80 MiB (padded with spaces, as the writer pads) are read, and the third's declared 99 MiB passes the 256 MiB budget
// before a byte of it is read. A sparse file makes that third header large without writing it, so the reader would
// refuse its zero bytes (`RRS-E60xx`) if it got that far.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_stops_at_the_header_budget_before_reading_a_header() {
    let paths = test_paths("model-inspect-budget");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let root = cache_folder(&paths);
    cached_snapshot(&root, "acme/huge", COMMIT, &[("config.json", llama_config())]);
    let repository_dir = repo_dir(&root, "acme/huge");
    for index in 0..2 {
        let mut header = b"{}".to_vec();
        header.resize(usize::try_from(READ_HEADER_BYTES).unwrap(), b' ');
        let mut bytes = READ_HEADER_BYTES.to_le_bytes().to_vec();
        bytes.extend_from_slice(&header);
        let blob_name = format!("read{index}");
        std::fs::write(blob_path(&repository_dir, &blob_name), bytes).unwrap();
        link_snapshot(&repository_dir, COMMIT, &format!("part{index}.safetensors"), &blob_name).unwrap();
    }
    let mut file = std::fs::File::create(blob_path(&repository_dir, "unread")).unwrap();
    file.write_all(&UNREAD_HEADER_BYTES.to_le_bytes()).unwrap();
    file.set_len(8 + UNREAD_HEADER_BYTES).unwrap();
    link_snapshot(&repository_dir, COMMIT, "part2.safetensors", "unread").unwrap();
    let model_ref = format!("hf:acme/huge@{COMMIT}");
    let answer = run(&running, "model.inspect", json!({ "model_ref": model_ref }), false).await;
    assert_eq!(response_codes(&answer), ["RRS-M2009"]);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// ---- Review round 1 of part A3 ----

/// The codes `model.inspect` answers for a snapshot already in the cache, within a bound so a blocked open fails the
/// test instead of hanging it.
async fn inspect_codes_of(running: &RunningDaemon, repository: &str) -> (String, String) {
    let model_ref = format!("hf:{repository}@{COMMIT}");
    let request = run(running, "model.inspect", json!({ "model_ref": model_ref }), false);
    // A blocked open would hold the answer: the timeout's Err fails the test here.
    let answer = tokio::time::timeout(Duration::from_secs(10), request).await.unwrap();
    let message = answer
        .diagnostics
        .first()
        .map(|diagnostic| diagnostic.message.clone())
        .unwrap_or_default();
    (response_codes(&answer).join(","), message)
}

/// A snapshot of `repository` with a config and an index whose one tensor `a` is in the shard `shard`.
fn snapshot_with_shard(paths: &DataPaths, repository: &str, shard: &str) -> PathBuf {
    let index = json!({"weight_map": {"a": shard}}).to_string();
    cached_snapshot(
        &cache_folder(paths),
        repository,
        COMMIT,
        &[
            ("config.json", llama_config()),
            ("model.safetensors.index.json", index.into_bytes()),
        ],
    )
}

// Contracts 6.6, "Inputs are untrusted and bounded before they reach a path" and the link rule, for the shards an
// index names: an absolute name or one that climbs is RRS-M2006 before any open (the file's first 8 bytes, read as a
// header length, would otherwise come back in an RRS-E6003 message); a FIFO, a link out of blobs and a file behind a
// linked folder are RRS-M2007, and nothing outside the snapshot is read.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_never_opens_a_shard_outside_the_snapshot() {
    let paths = test_paths("model-inspect-shard-names");
    let running = daemon_with_hub(&paths, None, &[]).await;
    std::fs::create_dir_all(&paths.cache).unwrap();
    let secret = paths.cache.join("secret.txt");
    std::fs::write(&secret, b"SECRETKY and more").unwrap();
    let secret_as_length = u64::from_le_bytes(*b"SECRETKY").to_string();
    let absolute = secret.to_string_lossy().into_owned();
    for (repository, shard) in [
        ("acme/absolute", absolute.as_str()),
        ("acme/climbs", "../../../../secret.txt"),
    ] {
        snapshot_with_shard(&paths, repository, shard);
        let (codes, message) = inspect_codes_of(&running, repository).await;
        assert_eq!(codes, "RRS-M2006", "{repository}");
        assert!(!message.contains(&secret_as_length), "{message}");
    }
    let outside = paths.cache.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("w.safetensors"), safetensors_bytes(&[("a", 2)])).unwrap();

    let fifo = snapshot_with_shard(&paths, "acme/fifo", "w.safetensors");
    let made = std::process::Command::new("mkfifo")
        .arg(fifo.join("w.safetensors"))
        .status()
        .unwrap();
    assert!(made.success());
    let linked = snapshot_with_shard(&paths, "acme/linked-out", "w.safetensors");
    std::os::unix::fs::symlink(outside.join("w.safetensors"), linked.join("w.safetensors")).unwrap();
    let nested = snapshot_with_shard(&paths, "acme/nested-folder", "sub/w.safetensors");
    std::os::unix::fs::symlink(&outside, nested.join("sub")).unwrap();
    for repository in ["acme/fifo", "acme/linked-out", "acme/nested-folder"] {
        let (codes, message) = inspect_codes_of(&running, repository).await;
        assert_eq!(codes, "RRS-M2007", "{repository}");
        assert!(message.contains("missing or not a file of the cache"), "{message}");
    }
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// "Reading the cache never follows a link out of it": a repository folder, `snapshots` folder or commit folder that
// is a link is not in the cache, for model.inspect (RRS-M2001) and model.list (no row).
#[tokio::test(flavor = "multi_thread")]
async fn linked_cache_folders_are_never_read() {
    let paths = test_paths("model-linked-folders");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let outside_root = paths.cache.join("outside-hub");
    let outside = cached_snapshot(
        &outside_root,
        REPOSITORY,
        COMMIT,
        &[
            ("config.json", llama_config()),
            ("model.safetensors", safetensors_bytes(&[("a", 2)])),
        ],
    );
    let outside_repository = outside.parent().unwrap().parent().unwrap().to_path_buf();
    let repository_dir = repo_dir(&cache_folder(&paths), REPOSITORY);
    let cases = [
        ("repository", outside_repository.clone(), repository_dir.clone()),
        (
            "snapshots",
            outside_repository.join("snapshots"),
            repository_dir.join("snapshots"),
        ),
        ("commit", outside.clone(), repository_dir.join("snapshots").join(COMMIT)),
    ];
    for (level, target, link) in cases {
        let _ = std::fs::remove_dir_all(&repository_dir);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let (codes, _) = inspect_codes_of(&running, REPOSITORY).await;
        assert_eq!(codes, "RRS-M2001", "{level}");
        let models = listed(&run(&running, "model.list", json!({}), false).await);
        assert!(models.is_empty(), "{level}: {models:?}");
    }
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Names from the cache reach a message as one bounded printable line: no escape sequence, no bidirectional override,
// not the 100,000 characters the index gave.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_messages_show_cache_names_bounded_and_clean() {
    let paths = test_paths("model-inspect-names");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let hostile = format!("\u{1b}[31m\u{202e}{}", "t".repeat(100_000));
    let index = json!({"weight_map": {"a": "w.safetensors", hostile.clone(): "w.safetensors"}}).to_string();
    cached_snapshot(
        &cache_folder(&paths),
        "acme/hostile",
        COMMIT,
        &[
            ("config.json", llama_config()),
            ("model.safetensors.index.json", index.into_bytes()),
            ("w.safetensors", safetensors_bytes(&[("a", 2)])),
        ],
    );
    let (codes, message) = inspect_codes_of(&running, "acme/hostile").await;
    assert_eq!(codes, "RRS-M2007");
    assert!(message.len() < 1024, "{} bytes", message.len());
    assert!(
        !message.contains('\u{1b}') && !message.contains('\u{202e}'),
        "{message:?}"
    );
    let missing = format!("e\u{1b}[2J\u{2066}{}.safetensors", "s".repeat(900));
    snapshot_with_shard(&paths, "acme/hostile-shard", &missing);
    let (codes, message) = inspect_codes_of(&running, "acme/hostile-shard").await;
    assert_eq!(codes, "RRS-M2007");
    assert!(message.len() < 1024, "{} bytes", message.len());
    assert!(
        !message.contains('\u{1b}') && !message.contains('\u{2066}'),
        "{message:?}"
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The 4 MiB bound of config.json (a sparse 5 MiB file is refused by its length, not parsed) and the regular-file
// check on the open handle (a config.json whose blob is a folder).
#[tokio::test(flavor = "multi_thread")]
async fn inspect_bounds_config_json_and_reads_only_regular_files() {
    let paths = test_paths("model-inspect-config");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let root = cache_folder(&paths);
    let weights = ("model.safetensors", safetensors_bytes(&[("a", 2)]));
    cached_snapshot(&root, "acme/large-config", COMMIT, std::slice::from_ref(&weights));
    let large = repo_dir(&root, "acme/large-config");
    let file = std::fs::File::create(blob_path(&large, "largeconfig")).unwrap();
    file.set_len(5 * 1024 * 1024).unwrap();
    link_snapshot(&large, COMMIT, "config.json", "largeconfig").unwrap();
    let (codes, message) = inspect_codes_of(&running, "acme/large-config").await;
    assert_eq!(codes, "RRS-M1004");
    assert!(message.contains("larger than 4 MiB"), "{message}");

    cached_snapshot(&root, "acme/folder-config", COMMIT, &[weights]);
    let folder = repo_dir(&root, "acme/folder-config");
    std::fs::create_dir_all(blob_path(&folder, "folderblob")).unwrap();
    link_snapshot(&folder, COMMIT, "config.json", "folderblob").unwrap();
    let (codes, message) = inspect_codes_of(&running, "acme/folder-config").await;
    assert_eq!(codes, "RRS-M1004");
    assert!(message.contains("missing or not a file"), "{message}");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Every top-level safetensors file is seen whatever the directory order: one beside 4,100 other entries is read.
#[tokio::test(flavor = "multi_thread")]
async fn inspect_finds_the_weights_among_many_entries() {
    let paths = test_paths("model-inspect-many");
    let running = daemon_with_hub(&paths, None, &[]).await;
    let snapshot = cached_snapshot(
        &cache_folder(&paths),
        "acme/many",
        COMMIT,
        &[
            ("config.json", llama_config()),
            ("model.safetensors", safetensors_bytes(&[("a", 2)])),
        ],
    );
    for index in 0..4100 {
        std::fs::write(snapshot.join(format!("note{index}.txt")), b"").unwrap();
    }
    let model_ref = format!("hf:acme/many@{COMMIT}");
    let answer = run(&running, "model.inspect", json!({ "model_ref": model_ref }), false).await;
    assert_eq!(ok_result(&answer)["size_bytes"], 8);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Step 6: too little disk is RRS-S3001 after the plan and before the license and the submit; a dry run still plans.
#[tokio::test(flavor = "multi_thread")]
async fn a_download_without_the_disk_for_it_is_refused_and_submits_nothing() {
    let paths = test_paths("model-no-disk");
    let hub = FakeHub::start(vec![fake_repo(REPOSITORY, None)]).await;
    let margin = format!("storage.free_space_margin_bytes={}", u64::MAX / 2);
    let running = daemon_with_hub(&paths, Some(&hub), &[margin.as_str()]).await;
    let arguments = json!({"model_ref": REPOSITORY});
    let plan = ok_result(&run(&running, "model.download", arguments.clone(), true).await)["plan"].clone();
    assert_eq!(plan["enough_space"], false);
    let refused = run(&running, "model.download", arguments, false).await;
    assert_eq!(response_codes(&refused), ["RRS-S3001"]);
    assert_eq!(job_count(&running).await, 0);
    assert!(hub.file_requests("model.safetensors").is_empty());
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Step 4: a damaged secrets.enc (RRS-S4006) is the answer in place of the Hub's 404, since the token it hides might
// have opened the repository; with the file whole, the same request is the Hub's RRS-N3004.
#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_token_file_replaces_the_hubs_not_found() {
    let paths = test_paths("model-damaged-token");
    let hub = FakeHub::start(vec![fake_repo(REPOSITORY, None)]).await;
    hub.add_account(HF_TOKEN, "granted");
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    ok_result(&run(&running, "hf.login", json!({"token": HF_TOKEN}), false).await);
    let unknown = json!({"model_ref": "acme/unknown"});
    assert_eq!(
        response_codes(&run(&running, "model.download", unknown.clone(), true).await),
        ["RRS-N3004"]
    );
    let secrets_path = rastai_core::paths::encrypted_secrets_path(&paths);
    assert!(secrets_path.exists(), "the token is in secrets.enc");
    std::fs::write(&secrets_path, b"damaged").unwrap();
    assert_eq!(
        response_codes(&run(&running, "model.download", unknown, true).await),
        ["RRS-S4006"]
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// job.cancel through the command on a download caught mid-file: the job ends cancelled, nothing is indexed, and it
// is never sent again.
#[tokio::test(flavor = "multi_thread")]
async fn a_download_cancelled_mid_file_ends_cancelled() {
    let paths = test_paths("model-download-cancel");
    let mut repo = fake_repo(REPOSITORY, None);
    let weights = &mut repo.files[1];
    weights.drop_after = Some(16);
    weights.drop_every_time = true;
    weights.stalls_at_drop = true;
    let hub = FakeHub::start(vec![repo]).await;
    let running = daemon_with_hub(&paths, Some(&hub), &[]).await;
    let answer = run(&running, "model.download", json!({"model_ref": REPOSITORY}), false).await;
    assert!(answer.ok, "{:?}", answer.diagnostics);
    wait_for_job(&running, &answer.job_id, "running").await;
    let started = Instant::now();
    while hub.file_requests("model.safetensors").is_empty() {
        assert!(started.elapsed() < END_WAIT, "the job never asked for the file");
        tokio::time::sleep(WAIT_STEP).await;
    }
    let cancel = run(&running, "job.cancel", json!({"job_id": answer.job_id}), false).await;
    assert!(cancel.ok, "{:?}", cancel.diagnostics);
    wait_for_job(&running, &answer.job_id, "cancelled").await;
    rastai_server::scheduler::downloads::resubmit_lost_downloads(&running.server).await;
    assert_eq!(job_count(&running).await, 1);
    let models = listed(&run(&running, "model.list", json!({}), false).await);
    assert!(models.iter().all(|model| model["model_hash"] == ""), "{models:?}");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}
