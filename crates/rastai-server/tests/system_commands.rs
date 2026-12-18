//! `system.hardware`, `system.env.list` and `system.env.install` (contracts 6.6; M2-19 part B), the `daemon_task`
//! job that holds `EnsureEnvironment` and the `RRS-H2006` hold of a job waiting for its environment (contracts 4.4),
//! through a daemon whose embedded node finds a test bundle (the repository's `environments.json` and cpu project) and
//! a stand-in uv: a shell script that writes the environment's `bin/python` (itself a stand-in that prints a check
//! line) or stalls or fails as the test says. Nothing is downloaded and no real uv runs.
//!
//! Unix only: the stand-ins are shell scripts and the node serves a Unix socket.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::paths::{DataPaths, daemon_events_log_path, environments_dir};
use rastai_core::principal::owner_principal;
use rastai_formats::documents::run_record::RunKind;
use rastai_formats::hashing::hash_bytes;
use rastai_node::environments::EnvironmentOptions;
use rastai_node::jobs::signals::{is_running_process, read_process_identity};
use rastai_proto::commands::v1::ExecuteResponse;
use rastai_proto::common::v1::JobState;
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{BusEvent, EventRecord};
use rastai_proto::node::v1::{EnsureEnvironmentRequest, JobKind, JobSpec};
use rastai_server::daemon::{DaemonOptions, RunningDaemon};
use rastai_server::events::bus::subscribe;
use rastai_server::nodes::reconcile::{mark_running_jobs_lost, reconcile_node};
use rastai_server::scheduler::daemon_tasks::{installs_handed_to_loop, start_environment_install};
use rastai_server::scheduler::launch::RunStart;
use rastai_server::scheduler::queue::submit_job;
use rastai_store::event_log::reader::{FrameRead, open_event_log, read_next_frame};
use rastai_store::index::reads::open_index_reader;
use rastai_store::index::runs::{JobFilter, JobRow, get_job, list_jobs};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;
use rastai_transport::http_client::sha256_digest;
use serde_json::{Value, json};

use common::{
    QUIET_NODE_FLAG, execute_request, ok_result, options_on_any_port, remove_test_folder, response_codes, run_command,
    start_daemon_in_test, stop_test_daemon, test_paths,
};

/// The repository's bundle files, relative to this crate.
const REPOSITORY_ENVS: &str = "../../python/envs";
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_STEP: Duration = Duration::from_millis(20);
const WAIT_LIMIT: Duration = Duration::from_secs(30);
/// What the stand-in check prints: a CPU torch.
const GOOD_CHECK_LINE: &str = r#"{"format_version": 1, "python_version": "3.12.3", "torch_version": "2.14.1+cpu", "backend": "cpu", "backend_version": "", "visible_devices": []}"#;
/// The disk margin every test runs with, so the test machine's free disk always fits the cpu download.
const NO_MARGIN_FLAG: &str = "storage.free_space_margin_bytes=0";
/// A margin no disk has, so any plan that isn't ready fails its space check.
const HUGE_MARGIN_FLAG: &str = "storage.free_space_margin_bytes=4611686018427387903";
const HOUR_SECONDS: u64 = 3600;
/// environments.json's `expected_download_gib` of cpu, in bytes (rounded up, as the node does).
fn cpu_expected_download_bytes() -> u64 {
    (0.74_f64 * 1024.0 * 1024.0 * 1024.0).ceil() as u64
}

// ---- The bundle and the stand-ins ----

/// How the stand-in uv behaves, read from `uv-mode` each time it runs.
#[derive(Debug, Clone, Copy)]
enum UvMode {
    Succeed,
    /// Prints a download line, then sleeps as the same process, so the test can cancel or stop the daemon mid-sync.
    Stall,
    HashMismatch,
}

fn set_uv_mode(record: &Path, mode: UvMode) {
    let word = match mode {
        UvMode::Succeed => "succeed",
        UvMode::Stall => "stall",
        UvMode::HashMismatch => "hash-mismatch",
    };
    fs::write(record.join("uv-mode"), word).unwrap();
}

/// The stand-in uv. `exec sleep` keeps its process id, so the process a stall leaves is the one the node recorded.
fn fake_uv_script(record: &Path) -> String {
    let record = record.display();
    format!(
        r#"#!/bin/sh
record='{record}'
echo "$*" >> "$record/uv-calls.txt"
echo $$ > "$record/uv-pid.txt"
mode=$(cat "$record/uv-mode")
mkdir -p "$UV_PROJECT_ENVIRONMENT/bin"
echo "Resolved 53 packages in 3ms" >&2
case "$mode" in
  stall)
    echo "Downloading torch (870.1MiB)" >&2
    exec sleep 600 ;;
  hash-mismatch)
    echo 'error: Hash mismatch for `torch==2.14.1+cpu`' >&2
    exit 2 ;;
esac
echo "Downloading torch (870.1MiB)" >&2
cp "$record/fake-python" "$UV_PROJECT_ENVIRONMENT/bin/python"
echo "Installed 53 packages in 1.2s" >&2
"#
    )
}

/// The stand-in interpreter: the check line for `rastai_worker check`, and an exit for anything else (a job's run).
fn fake_python_script() -> String {
    format!("#!/bin/sh\necho '{GOOD_CHECK_LINE}'\nexit 0\n")
}

/// A stand-in tool, copied into place so no open file of this process keeps it busy (ETXTBSY).
fn write_tool(path: &Path, script: &str) {
    let staging = path.with_extension("staging");
    fs::write(&staging, script).unwrap();
    let copied = std::process::Command::new("cp")
        .arg(&staging)
        .arg(path)
        .status()
        .unwrap();
    assert!(copied.success());
    fs::remove_file(&staging).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The test's record folder: the stand-ins' files and what they write.
fn record_folder(paths: &DataPaths) -> PathBuf {
    paths.state.join("record")
}

/// The bundle (environments.json and the cpu project) and the stand-ins, with a uv that succeeds. Returns the
/// options that point the embedded node at them.
fn prepare_bundle(paths: &DataPaths) -> EnvironmentOptions {
    let record = record_folder(paths);
    let envs = record.join("bundle/envs");
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join(REPOSITORY_ENVS);
    fs::create_dir_all(envs.join("cpu")).unwrap();
    fs::copy(repository.join("environments.json"), envs.join("environments.json")).unwrap();
    for file in ["pyproject.toml", "uv.lock"] {
        fs::copy(repository.join("cpu").join(file), envs.join("cpu").join(file)).unwrap();
    }
    fs::create_dir_all(record.join("uv-bin")).unwrap();
    let uv_script = fake_uv_script(&record);
    write_tool(&record.join("uv-bin/uv"), &uv_script);
    write_tool(&record.join("fake-python"), &fake_python_script());
    set_uv_mode(&record, UvMode::Succeed);
    EnvironmentOptions {
        projects_folder: envs,
        uv_folders: vec![record.join("uv-bin")],
        uv_sha256: sha256_digest(uv_script.as_bytes()),
        check_timeout: CHECK_TIMEOUT,
    }
}

fn cpu_lock_hash() -> String {
    let lock = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(REPOSITORY_ENVS)
        .join("cpu/uv.lock");
    hash_bytes(&fs::read(lock).unwrap())
}

fn uv_calls(paths: &DataPaths) -> usize {
    let text = fs::read_to_string(record_folder(paths).join("uv-calls.txt")).unwrap_or_default();
    text.lines().count()
}

/// A daemon on `paths` whose embedded node uses the bundle `bundle`, with `extra_flags`.
async fn daemon_with_bundle(paths: &DataPaths, bundle: &EnvironmentOptions, extra_flags: &[&str]) -> RunningDaemon {
    start_daemon_in_test(paths, &bundle_options(bundle, extra_flags)).await
}

fn bundle_options(bundle: &EnvironmentOptions, extra_flags: &[&str]) -> DaemonOptions {
    let mut set_flags = vec![NO_MARGIN_FLAG.to_string()];
    set_flags.extend(extra_flags.iter().map(|flag| (*flag).to_string()));
    DaemonOptions {
        set_flags,
        uv_environments: Some(bundle.clone()),
        ..options_on_any_port()
    }
}

/// A daemon whose scheduler passes only when woken (its tick an hour) and whose node beats only on a change: a job
/// that leaves the queue proves something woke the scheduler.
async fn daemon_woken_only(paths: &DataPaths, bundle: &EnvironmentOptions) -> RunningDaemon {
    let options = DaemonOptions {
        scheduler_tick_seconds: Some(HOUR_SECONDS),
        ..bundle_options(bundle, &[QUIET_NODE_FLAG])
    };
    start_daemon_in_test(paths, &options).await
}

// ---- Commands and waits ----

async fn run(running: &RunningDaemon, command_id: &str, arguments: Value, dry_run: bool) -> ExecuteResponse {
    let mut request = execute_request(command_id, &arguments.to_string());
    request.dry_run = dry_run;
    run_command(&running.server, &owner_principal(), request).await
}

/// `job.get`'s answer for the job.
async fn job_summary(running: &RunningDaemon, job_id: &str) -> Value {
    let answer = run(running, "job.get", json!({"job_id": job_id}), false).await;
    ok_result(&answer)["job"].clone()
}

async fn wait_for_state(running: &RunningDaemon, job_id: &str, states: &[&str]) -> Value {
    let started = Instant::now();
    loop {
        let job = job_summary(running, job_id).await;
        if states.contains(&job["state"].as_str().unwrap_or_default()) {
            return job;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the job never became {states:?}: {job}");
        tokio::time::sleep(WAIT_STEP).await;
    }
}

async fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < WAIT_LIMIT, "waited {WAIT_LIMIT:?} for {what}");
        tokio::time::sleep(WAIT_STEP).await;
    }
}

fn job_count(running: &RunningDaemon) -> usize {
    let reader = open_index_reader(&running.server.store.index_readers).unwrap();
    list_jobs(&reader, &JobFilter::default()).unwrap().len()
}

/// The `jobs` row's own `error_code`, read from the index, not through the commands.
fn stored_error_code(running: &RunningDaemon, job_id: &str) -> String {
    let reader = open_index_reader(&running.server.store.index_readers).unwrap();
    get_job(&reader, job_id).unwrap().unwrap().error_code
}

/// Every bus event from now on, collected in the background.
fn collect_events(running: &RunningDaemon) -> Arc<Mutex<Vec<BusEvent>>> {
    let collected = Arc::new(Mutex::new(Vec::new()));
    let mut receiver = subscribe(&running.server.bus);
    let sink = Arc::clone(&collected);
    tokio::spawn(async move {
        while let Ok(event) = receiver.recv().await {
            sink.lock().unwrap().push(event);
        }
    });
    collected
}

/// The `job.state_changed` moves of the job seen on the bus, as `from → to` state numbers.
fn state_moves(events: &Arc<Mutex<Vec<BusEvent>>>, job_id: &str) -> Vec<(i32, i32)> {
    let events = events.lock().unwrap();
    events
        .iter()
        .filter_map(
            |event| match event.payload.as_ref().and_then(|payload| payload.payload.as_ref()) {
                Some(Payload::JobStateChanged(change)) if change.job_id == job_id => {
                    Some((change.from_state, change.to_state))
                }
                _ => None,
            },
        )
        .collect()
}

/// Every record of the daemon log, in order: what the daemon recorded durably, whenever a test subscribed.
fn logged_records(paths: &DataPaths) -> Vec<EventRecord> {
    let mut reader = open_event_log(&daemon_events_log_path(paths)).unwrap();
    let mut records = Vec::new();
    while let FrameRead::Record(record) = read_next_frame(&mut reader).unwrap() {
        records.push(record);
    }
    records
}

/// The codes of the `diagnostic.reported` records about the subject, from the daemon log.
fn logged_codes(paths: &DataPaths, subject_id: &str) -> Vec<String> {
    logged_records(paths)
        .into_iter()
        .filter_map(|record| match record.payload.and_then(|payload| payload.payload) {
            Some(Payload::DiagnosticReported(reported)) if reported.subject_id == subject_id => {
                reported.diagnostic.map(|diagnostic| diagnostic.code)
            }
            _ => None,
        })
        .collect()
}

/// The `job.state_changed` moves of the job in the daemon log, as `from → to` state numbers.
fn logged_moves(paths: &DataPaths, job_id: &str) -> Vec<(i32, i32)> {
    logged_records(paths)
        .into_iter()
        .filter_map(|record| match record.payload.and_then(|payload| payload.payload) {
            Some(Payload::JobStateChanged(change)) if change.job_id == job_id => {
                Some((change.from_state, change.to_state))
            }
            _ => None,
        })
        .collect()
}

fn progress_messages(events: &Arc<Mutex<Vec<BusEvent>>>, job_id: &str) -> Vec<String> {
    let events = events.lock().unwrap();
    events
        .iter()
        .filter(|event| event.event_type == "job.progress" && event.subject_id == job_id)
        .filter_map(
            |event| match event.payload.as_ref().and_then(|payload| payload.payload.as_ref()) {
                Some(Payload::JobProgress(progress)) => Some(progress.message.clone()),
                _ => None,
            },
        )
        .collect()
}

fn moves(pairs: &[(JobState, JobState)]) -> Vec<(i32, i32)> {
    pairs.iter().map(|(from, to)| (*from as i32, *to as i32)).collect()
}

fn is_alive(pid: u32) -> bool {
    read_process_identity(pid).is_some_and(|identity| is_running_process(&identity))
}

/// A queued train job in the cpu environment, as `train.start` would submit it.
async fn submit_cpu_train_job(running: &RunningDaemon) -> String {
    let spec = JobSpec {
        run_id: new_id(IdPrefix::Run).unwrap(),
        kind: JobKind::Train as i32,
        environment_id: "cpu".to_string(),
        ..JobSpec::default()
    };
    let run = RunStart {
        project_id: String::new(),
        kind: RunKind::Train,
        recipe: "classification".to_string(),
        seed: Some(1),
    };
    let node_id = running.embedded_node.node_id.clone();
    submit_job(&running.server, spec, &node_id, Some(run)).await.unwrap()
}

// ---- system.hardware and system.env.list ----

// Contracts 6.6: both answer the embedded node for an empty `node_id`, from a GetHardware made now; the list is the
// node's one entry per id, here the cpu environment not installed yet, with its lock and expected download. A node id
// the daemon doesn't know is RRS-N0008 for all three commands.
#[tokio::test(flavor = "multi_thread")]
async fn hardware_and_the_environment_list_come_from_the_node_now() {
    let paths = test_paths("sys-hardware");
    let bundle = prepare_bundle(&paths);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let node_id = running.embedded_node.node_id.clone();

    let hardware = ok_result(&run(&running, "system.hardware", json!({}), false).await);
    assert_eq!(hardware["node_id"], node_id.as_str());
    assert!(
        hardware["hardware"]["cpu_count"].as_u64().unwrap_or(0) > 0,
        "{hardware}"
    );
    assert!(hardware["hardware"]["backend"].is_string(), "{hardware}");
    let named = ok_result(&run(&running, "system.hardware", json!({"node_id": node_id}), false).await);
    assert_eq!(named["node_id"], node_id.as_str());

    let listed = ok_result(&run(&running, "system.env.list", json!({}), false).await);
    let cpu = listed["environments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["environment_id"] == "cpu")
        .unwrap()
        .clone();
    let expected = json!({
        "environment_id": "cpu",
        "lock_hash": cpu_lock_hash(),
        "expected_download_bytes": cpu_expected_download_bytes().to_string(),
    });
    assert_eq!(cpu, expected, "not ready: no path, no versions, no `ready`");

    let unknown = json!({"node_id": "node_unknown"});
    let unknown_install = json!({"node_id": "node_unknown", "backend": "cpu"});
    for (command_id, arguments) in [
        ("system.hardware", &unknown),
        ("system.env.list", &unknown),
        ("system.env.install", &unknown_install),
    ] {
        let refused = run(&running, command_id, arguments.clone(), false).await;
        assert_eq!(response_codes(&refused), ["RRS-N0008"], "{command_id}");
    }
    assert_eq!(job_count(&running), 0);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// ---- system.env.install ----

// Contracts 6.6 "Dry runs change nothing": the plan comes from the listed entry and the free disk; no job, row or
// folder is made and uv never runs. A backend the node doesn't list is RRS-N0004, dry run or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_plans_and_changes_nothing() {
    let paths = test_paths("sys-env-dry");
    let bundle = prepare_bundle(&paths);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), true).await;
    let plan = ok_result(&answer)["plan"].clone();
    assert!(answer.job_id.is_empty());
    assert_eq!(plan["environment_id"], "cpu");
    assert_eq!(plan["backend"], "cpu");
    assert_eq!(plan["lock_hash"], cpu_lock_hash());
    assert_eq!(plan["size_bytes"], cpu_expected_download_bytes());
    assert_eq!(plan["ready"], false);
    assert_eq!(plan["enough_space"], true);
    assert!(plan["free_bytes"].as_u64().unwrap() > 0);
    assert_eq!(job_count(&running), 0);
    assert_eq!(uv_calls(&paths), 0);
    assert!(fs::read_dir(environments_dir(&paths)).map_or(true, |mut entries| entries.next().is_none()));

    for dry_run in [true, false] {
        let refused = run(&running, "system.env.install", json!({"backend": "rocm"}), dry_run).await;
        assert_eq!(response_codes(&refused), ["RRS-N0004"], "dry run {dry_run}");
    }
    assert_eq!(job_count(&running), 0);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 6.6: a plan that doesn't fit and isn't ready is RRS-S3001 before any job; its dry run still answers the
// plan, with `enough_space` false.
#[tokio::test(flavor = "multi_thread")]
async fn an_install_that_wont_fit_is_rrs_s3001_before_any_job() {
    let paths = test_paths("sys-env-full");
    let bundle = prepare_bundle(&paths);
    let huge_margin = format!("storage.free_space_margin_bytes={}", u64::MAX / 2);
    let running = daemon_with_bundle(&paths, &bundle, &[&huge_margin]).await;
    let dry = run(&running, "system.env.install", json!({"backend": "cpu"}), true).await;
    assert_eq!(ok_result(&dry)["plan"]["enough_space"], false);
    let refused = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_eq!(response_codes(&refused), ["RRS-S3001"]);
    assert!(refused.job_id.is_empty());
    assert_eq!(job_count(&running), 0);
    assert_eq!(uv_calls(&paths), 0);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4: the install is a `daemon_task` job with no run, written `starting`, then `running` once the stream
// opened, then `succeeded` on the ready info; each progress is a `job.progress` about the job. Afterwards the list
// says ready, and a second install of a ready environment succeeds at once without uv.
#[tokio::test(flavor = "multi_thread")]
async fn an_install_is_a_daemon_task_that_ends_with_the_environment_ready() {
    let paths = test_paths("sys-env-install");
    let bundle = prepare_bundle(&paths);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let events = collect_events(&running);
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_eq!(ok_result(&answer)["plan"]["ready"], false);
    let job_id = answer.job_id.clone();
    assert!(job_id.starts_with("job_"), "{answer:?}");
    let job = wait_for_state(&running, &job_id, &["succeeded", "failed", "cancelled"]).await;
    assert_eq!(job["state"], "succeeded", "{job}");
    assert_eq!(job["kind"], "daemon_task");
    assert_eq!(job["run_id"], "");
    assert_eq!(job["node_id"], running.embedded_node.node_id.as_str());
    wait_until("the end's record on the bus", || {
        state_moves(&events, &job_id).len() == 2
    })
    .await;
    let expected = moves(&[
        (JobState::Starting, JobState::Running),
        (JobState::Running, JobState::Succeeded),
    ]);
    assert_eq!(state_moves(&events, &job_id), expected);
    let progress = progress_messages(&events, &job_id);
    assert!(
        progress
            .iter()
            .any(|line| line.starts_with("resolving: expected download")),
        "{progress:?}"
    );
    assert_eq!(
        progress.last().map(String::as_str),
        Some("ready: ready"),
        "{progress:?}"
    );
    assert_eq!(uv_calls(&paths), 1);

    let listed = ok_result(&run(&running, "system.env.list", json!({}), false).await);
    let cpu = &listed["environments"][0];
    assert_eq!(cpu["ready"], true, "{listed}");
    assert_eq!(cpu["lock_hash"], cpu_lock_hash());
    assert!(
        cpu["path"]
            .as_str()
            .unwrap()
            .ends_with(&format!("cpu-{}", &cpu_lock_hash()[7..19]))
    );

    let again = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_eq!(ok_result(&again)["plan"]["ready"], true);
    assert_ne!(
        again.job_id, job_id,
        "an install that ended is no longer live (review round 2, R6)"
    );
    let second = wait_for_state(&running, &again.job_id, &["succeeded", "failed", "cancelled"]).await;
    assert_eq!(second["state"], "succeeded", "{second}");
    assert_eq!(uv_calls(&paths), 1, "a ready environment is reused without uv");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 6.6, review round 1 (question 3, M5): a plan that is already `ready` ends `succeeded` at once, with no
// EnsureEnvironment call and no sync, here ready only through a developer's `<data>/envs/cpu-dev`; and RRS-S3001 never
// refuses a ready plan, even with a margin no disk has.
#[tokio::test(flavor = "multi_thread")]
async fn a_ready_plan_ends_succeeded_at_once_without_a_sync() {
    let paths = test_paths("sys-env-ready");
    let bundle = prepare_bundle(&paths);
    fs::create_dir_all(environments_dir(&paths).join("cpu-dev/bin")).unwrap();
    let running = daemon_with_bundle(&paths, &bundle, &[HUGE_MARGIN_FLAG]).await;
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    let plan = ok_result(&answer)["plan"].clone();
    assert_eq!(plan["ready"], true, "{plan}");
    assert_eq!(plan["lock_hash"], "", "ready through the developer folder");
    assert_eq!(plan["enough_space"], false);
    let job = wait_for_state(&running, &answer.job_id, &["succeeded", "failed", "cancelled"]).await;
    assert_eq!(job["state"], "succeeded", "{job}");
    let expected = moves(&[
        (JobState::Starting, JobState::Running),
        (JobState::Running, JobState::Succeeded),
    ]);
    assert_eq!(logged_moves(&paths, &answer.job_id), expected);
    assert_eq!(uv_calls(&paths), 0, "no sync");
    let uv_folder = environments_dir(&paths).join(format!("cpu-{}", &cpu_lock_hash()[7..19]));
    assert!(!uv_folder.exists(), "no EnsureEnvironment: the node made no uv folder");
    let again = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_ne!(
        again.job_id, answer.job_id,
        "a ready install that ended is no longer live (review round 2, R6)"
    );
    wait_for_state(&running, &again.job_id, &["succeeded"]).await;
    // Review round 3 (S3): neither ready install was handed to the install loop, so neither could call the node. The
    // counter says it without racing the node. Then one install that does go through the loop (to an unconnected node)
    // is driven to its end; the loop takes its starts in order, so a stray ready install would have been taken first,
    // and uv still never ran.
    assert_eq!(
        installs_handed_to_loop(&running.server),
        0,
        "a ready plan never reaches the install loop"
    );
    let request = EnsureEnvironmentRequest {
        environment_id: "cpu".to_string(),
        ..EnsureEnvironmentRequest::default()
    };
    let through_loop = start_environment_install(&running.server, "node_unconnected", request, false)
        .await
        .unwrap();
    wait_for_state(&running, &through_loop, &["failed"]).await;
    assert_eq!(installs_handed_to_loop(&running.server), 1);
    assert_eq!(uv_calls(&paths), 0, "no sync");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 6.6, review round 2 (R7): a ready install's end wakes the scheduler too. The scheduler only passes when
// woken here: a job held for cpu stays queued after the cpu uv folder is made ready by hand (nothing woke it), and the
// install whose plan is now ready launches it at once, with no sync.
#[tokio::test(flavor = "multi_thread")]
async fn a_ready_install_wakes_the_scheduler() {
    let paths = test_paths("sys-env-ready-wake");
    let bundle = prepare_bundle(&paths);
    let running = daemon_woken_only(&paths, &bundle).await;
    let held = submit_cpu_train_job(&running).await;
    wait_until("the hold's record", || !logged_codes(&paths, &held).is_empty()).await;
    make_cpu_ready_by_hand(&paths);
    let listed = ok_result(&run(&running, "system.env.list", json!({}), false).await);
    assert_eq!(listed["environments"][0]["ready"], true, "{listed}");
    assert_eq!(
        job_summary(&running, &held).await["state"],
        "queued",
        "nothing woke the scheduler yet"
    );
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_eq!(ok_result(&answer)["plan"]["ready"], true);
    wait_for_state(&running, &answer.job_id, &["succeeded"]).await;
    wait_for_state(&running, &held, &["starting", "running", "succeeded", "failed"]).await;
    assert_eq!(uv_calls(&paths), 0);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

/// The cpu uv folder of the bundle's lock with its `.rastai-ready` marker and the stand-in interpreter, as a sync
/// would leave it.
fn make_cpu_ready_by_hand(paths: &DataPaths) {
    let lock_hash = cpu_lock_hash();
    let folder = environments_dir(paths).join(format!("cpu-{}", &lock_hash[7..19]));
    fs::create_dir_all(folder.join("bin")).unwrap();
    fs::copy(record_folder(paths).join("fake-python"), folder.join("bin/python")).unwrap();
    let marker = json!({
        "format_version": 1,
        "lock_hash": lock_hash,
        "python_version": "3.12.3",
        "torch_version": "2.14.1+cpu",
        "backend": "cpu",
    });
    fs::write(folder.join(".rastai-ready"), marker.to_string()).unwrap();
}

// Contracts 4.4, review round 1 (M18): `running` is recorded only once EnsureEnvironment's stream opened. A task whose
// node can't be reached moves `starting → failed` with the link's code, never through `running`.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_never_opens_fails_the_task_from_starting() {
    let paths = test_paths("sys-env-unopened");
    let bundle = prepare_bundle(&paths);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let request = EnsureEnvironmentRequest {
        environment_id: "cpu".to_string(),
        ..EnsureEnvironmentRequest::default()
    };
    let job_id = start_environment_install(&running.server, "node_unconnected", request, false)
        .await
        .unwrap();
    let job = wait_for_state(&running, &job_id, &["succeeded", "failed", "cancelled"]).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error_code"], "RRS-N2002");
    assert_eq!(
        logged_moves(&paths, &job_id),
        moves(&[(JobState::Starting, JobState::Failed)])
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 6.6: the node's failure becomes the job's error_code (here uv's hash mismatch, RRS-H2005).
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_sync_fails_the_job_with_the_nodes_code() {
    let paths = test_paths("sys-env-fail");
    let bundle = prepare_bundle(&paths);
    set_uv_mode(&record_folder(&paths), UvMode::HashMismatch);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    let job = wait_for_state(&running, &answer.job_id, &["succeeded", "failed", "cancelled"]).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error_code"], "RRS-H2005");
    let listed = ok_result(&run(&running, "system.env.list", json!({}), false).await);
    assert_eq!(
        listed["environments"][0].get("ready"),
        None,
        "still not ready: {listed}"
    );
    // Review round 2 (R6): the First Run's retry after a failure is a new job that runs, never the failed one.
    set_uv_mode(&record_folder(&paths), UvMode::Succeed);
    let retry = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_ne!(retry.job_id, answer.job_id);
    let retried = wait_for_state(&running, &retry.job_id, &["succeeded", "failed", "cancelled"]).await;
    assert_eq!(retried["state"], "succeeded", "{retried}");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4: the node's job list and a lost link never take a daemon task (no RRS-J3002, no `lost`); `job.cancel`
// records it `cancelled` and drops the stream, which kills uv; nothing moves it afterwards. A second install of the
// same environment while one is live answers that job.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_stops_uv_and_the_node_links_never_move_a_daemon_task() {
    let paths = test_paths("sys-env-cancel");
    let bundle = prepare_bundle(&paths);
    let record = record_folder(&paths);
    set_uv_mode(&record, UvMode::Stall);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let node_id = running.embedded_node.node_id.clone();
    // Review round 2 (N2): two installs at once are one job, and the id answered has its row at once.
    let (answer, concurrent) = tokio::join!(
        run(&running, "system.env.install", json!({"backend": "cpu"}), false),
        run(&running, "system.env.install", json!({"backend": "cpu"}), false)
    );
    let job_id = answer.job_id.clone();
    assert_eq!(concurrent.job_id, job_id);
    for answered in [&answer, &concurrent] {
        let found = run(&running, "job.get", json!({"job_id": answered.job_id}), false).await;
        assert!(found.ok, "{:?}", found.diagnostics);
    }
    wait_for_state(&running, &job_id, &["running"]).await;
    // Review round 1 (N3): a second install of the same environment answers the live job.
    let again = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    assert_eq!(again.job_id, job_id, "{again:?}");
    assert_eq!(job_count(&running), 1);
    let pid_file = record.join("uv-pid.txt");
    wait_until("uv to start", || pid_file.exists()).await;
    let uv_pid: u32 = fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    assert!(is_alive(uv_pid));

    reconcile_node(&running.server, &node_id).await;
    mark_running_jobs_lost(&running.server, &node_id).await;
    let after_links = job_summary(&running, &job_id).await;
    assert_eq!(after_links["state"], "running", "{after_links}");
    assert_eq!(after_links["error_code"], "");

    let cancelled = run(&running, "job.cancel", json!({"job_id": job_id}), false).await;
    assert_eq!(ok_result(&cancelled)["job"]["state"], "cancelled");
    wait_until("uv to be killed with the dropped stream", || !is_alive(uv_pid)).await;
    let job = job_summary(&running, &job_id).await;
    assert_eq!(job["state"], "cancelled");
    assert_eq!(job["error_code"], "");
    let again = run(&running, "job.cancel", json!({"job_id": job_id}), false).await;
    assert_eq!(response_codes(&again), ["RRS-J0004"], "an ended job can't be cancelled");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4: a daemon that stops mid-install takes the stream with it (uv dies); at the next start every live
// daemon task, `running` or still `starting`, is recorded `failed` with RRS-J3005 before the scheduler's first pass,
// and is never sent again.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_fails_the_live_daemon_task_with_rrs_j3005() {
    let paths = test_paths("sys-env-restart");
    let bundle = prepare_bundle(&paths);
    set_uv_mode(&record_folder(&paths), UvMode::Stall);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    let job_id = answer.job_id.clone();
    wait_for_state(&running, &job_id, &["running"]).await;
    let pid_file = record_folder(&paths).join("uv-pid.txt");
    wait_until("uv to start", || pid_file.exists()).await;
    let uv_pid: u32 = fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    // The other window: a daemon that stopped after the command wrote the `starting` row, before the stream opened.
    let unopened = new_id(IdPrefix::Job).unwrap();
    let starting = JobRow {
        job_id: unopened.clone(),
        run_id: String::new(),
        node_id: running.embedded_node.node_id.clone(),
        kind: "daemon_task".to_string(),
        state: "starting".to_string(),
        pid: None,
        process_group_id: None,
        exit_code: None,
        error_code: String::new(),
    };
    write_index(&running.server.store.index, IndexWrite::UpsertJob(starting))
        .await
        .unwrap();
    stop_test_daemon(running).await;
    wait_until("uv to die with the daemon's stream", || !is_alive(uv_pid)).await;

    set_uv_mode(&record_folder(&paths), UvMode::Succeed);
    let running = daemon_with_bundle(&paths, &bundle, &[]).await;
    let job = job_summary(&running, &job_id).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error_code"], "RRS-J3005");
    let never_opened = job_summary(&running, &unopened).await;
    assert_eq!(never_opened["state"], "failed", "{never_opened}");
    assert_eq!(never_opened["error_code"], "RRS-J3005");
    let jobs = ok_result(&run(&running, "job.list", json!({}), false).await);
    assert_eq!(jobs["jobs"].as_array().unwrap().len(), 2, "never resubmitted: {jobs}");
    let listed = ok_result(&run(&running, "system.env.list", json!({}), false).await);
    assert_eq!(
        listed["environments"][0].get("ready"),
        None,
        "a killed sync is never ready"
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// ---- The RRS-H2006 hold ----

// Contracts 4.4 "A job waiting for its environment": a train job in a cpu environment the node lists not ready stays
// `queued` with no state record; one `diagnostic.reported` RRS-H2006 about it is recorded per hold, `job.get` and
// `job.list` show RRS-H2006 while its row's own error_code stays ''. A later pass that holds it again adds no record
// (shown by a second job's hold, which comes from a pass that looked at the first job first). After a restart the
// hold is recorded again: a second record, read from the daemon log. The scheduler only passes when woken here (an
// hour's tick), so the job launching after the install proves that the install's end woke it.
#[tokio::test(flavor = "multi_thread")]
async fn a_job_waits_for_its_environment_until_the_install() {
    let paths = test_paths("sys-env-hold");
    let bundle = prepare_bundle(&paths);
    let running = daemon_woken_only(&paths, &bundle).await;
    let events = collect_events(&running);
    let first = submit_cpu_train_job(&running).await;
    wait_until("the hold's record", || !logged_codes(&paths, &first).is_empty()).await;
    assert_eq!(logged_codes(&paths, &first), ["RRS-H2006"]);
    let held = job_summary(&running, &first).await;
    assert_eq!(held["state"], "queued");
    assert_eq!(held["error_code"], "RRS-H2006");
    assert_eq!(
        stored_error_code(&running, &first),
        "",
        "the row's own error_code stays ''"
    );
    let listed = ok_result(&run(&running, "job.list", json!({"state": "queued"}), false).await);
    assert_eq!(listed["jobs"][0]["error_code"], "RRS-H2006", "{listed}");

    let second = submit_cpu_train_job(&running).await;
    wait_until("the second hold's record", || !logged_codes(&paths, &second).is_empty()).await;
    assert_eq!(logged_codes(&paths, &first), ["RRS-H2006"], "one record per hold");
    assert!(logged_moves(&paths, &first).is_empty(), "no queued → queued record");
    assert!(state_moves(&events, &first).is_empty());
    stop_test_daemon(running).await;

    let running = daemon_woken_only(&paths, &bundle).await;
    wait_until("the hold recorded again after the restart", || {
        logged_codes(&paths, &first).len() == 2 && logged_codes(&paths, &second).len() == 2
    })
    .await;
    assert!(job_is_held(&running, &first) && job_is_held(&running, &second));
    let answer = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    wait_for_state(&running, &answer.job_id, &["succeeded"]).await;
    let launched = wait_for_state(&running, &first, &["starting", "running", "succeeded", "failed"]).await;
    assert_ne!(launched["error_code"], "RRS-H2006", "{launched}");
    assert!(!job_is_held(&running, &first));
    assert_eq!(
        logged_codes(&paths, &first),
        ["RRS-H2006", "RRS-H2006"],
        "one record per daemon start"
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4 "The automatic run" and "A job waiting for its environment" (#370 item 1): `doctor_selftest` is a
// Python job, so system.doctor's job waits under RRS-H2006 while the cpu environment isn't ready; a second
// system.doctor answers that same queued job, and it leaves the queue only after system.env.install. The scheduler
// passes only when woken, so the launch after the install also shows the install's end woke it.
#[tokio::test(flavor = "multi_thread")]
async fn a_doctor_self_test_waits_for_its_environment_and_a_second_doctor_answers_it() {
    let paths = test_paths("sys-doctor-hold");
    let bundle = prepare_bundle(&paths);
    let running = daemon_woken_only(&paths, &bundle).await;
    let first = run(&running, "system.doctor", json!({}), false).await;
    let first_result = ok_result(&first).clone();
    assert!(!first.job_id.is_empty(), "{first_result}");
    wait_until("the self-test's hold", || job_is_held(&running, &first.job_id)).await;
    wait_until("the hold's record", || !logged_codes(&paths, &first.job_id).is_empty()).await;
    assert_eq!(logged_codes(&paths, &first.job_id), ["RRS-H2006"]);
    let held = job_summary(&running, &first.job_id).await;
    assert_eq!(held["state"], "queued");
    assert_eq!(held["kind"], "doctor_selftest");
    assert_eq!(held["error_code"], "RRS-H2006");

    let second = run(&running, "system.doctor", json!({}), false).await;
    assert_eq!(second.job_id, first.job_id, "the held job is the live self-test");
    assert_eq!(ok_result(&second)["run_id"], first_result["run_id"]);
    assert_eq!(job_count(&running), 1);

    let install = run(&running, "system.env.install", json!({"backend": "cpu"}), false).await;
    wait_for_state(&running, &install.job_id, &["succeeded"]).await;
    let launched = wait_for_state(&running, &first.job_id, &["starting", "running", "succeeded", "failed"]).await;
    assert_ne!(launched["error_code"], "RRS-H2006", "{launched}");
    assert!(!job_is_held(&running, &first.job_id));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

fn job_is_held(running: &RunningDaemon, job_id: &str) -> bool {
    rastai_server::scheduler::environment_holds::job_is_held_for_environment(&running.server, job_id)
}
