//! The model download's row of the crash-window table (contracts 4.4, "while the transfer runs"; M2-19): kill -9 the
//! daemon, and with it the embedded node that runs the node-native download job, while the weights' transfer runs.
//! The restarted node finds the job's `job.json` with no live node behind it, so the job is `failed` with
//! `RRS-J3007`; the daemon sends the same download again as a new job of the same run, with the note `RRS-J3004` on the
//! lost one, and the new job resumes the `.incomplete` file with a Range request and succeeds. The `models` row comes
//! from that job's `download.finished`, which says it didn't fetch every file.
//!
//! The fake Hub (fixtures/hf-server/fake_hub.rs) stalls the first answer for the weights after a known number of
//! bytes, so the kill lands with the transfer caught mid-file however fast the machine is; its later answers send the
//! rest. The daemon reaches it through `RASTAI_TEST_HF_HUB`, which only a debug `rastai` reads.

use rastai_core::paths::daemon_events_log_path;
use rastai_proto::events::v1::event_payload::Payload;
use serde_json::{Value, json};

use crate::fake_hub::{FakeFile, FakeHub, FakeRepo, sha256_hex};
use crate::kill_matrix::checks::{assert_catalog_code, job_failure, read_log, table_rows, unquoted};
use crate::kill_matrix::commands::{execute_ok, wait_for_job_state};
use crate::kill_matrix::daemon_process::{DaemonProcess, FakeHubTarget};
use crate::kill_matrix::scenario::Scenario;

const REPOSITORY: &str = "acme/tiny";
/// The folder name the Hugging Face cache gives `REPOSITORY`.
const REPOSITORY_FOLDER: &str = "models--acme--tiny";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const WEIGHTS: &str = "model.safetensors";
const WEIGHTS_BYTES: usize = 256 * 1024;
/// The bytes the header and its space padding take (a multiple of 8, as the safetensors format asks).
const HEADER_SPACE_BYTES: usize = 128;
/// The bytes the first answer for the weights sends before it stalls.
const STALL_AFTER_BYTES: usize = 64 * 1024;
const CACHE_FOLDER: &str = "hf-cache";
const LOST_CODE: &str = "RRS-J3007";
const RESENT_NOTE_CODE: &str = "RRS-J3004";

#[test]
#[ignore = "needs the debug rastai binary; just test-crash runs it"]
fn download_daemon_killed_mid_transfer_is_sent_again_and_resumes() {
    let scenario = Scenario::new("dl");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let weights = weights_bytes();
    let hub = runtime.block_on(FakeHub::start(vec![repository(&weights)]));
    let target = FakeHubTarget {
        port: hub.port(),
        cache_folder: scenario.folder.join(CACHE_FOLDER),
    };
    let first = DaemonProcess::start_with_hub(&scenario, None, Some(&target));
    let answer = execute_ok(&scenario.paths, "model.download", &json!({ "model_ref": REPOSITORY }));
    let lost_job_id = answer.job_id.clone();
    let incomplete = target
        .cache_folder
        .join(REPOSITORY_FOLDER)
        .join("blobs")
        .join(format!("{}.incomplete", sha256_hex(&weights)));
    scenario.wait_until("the weights' transfer to stall mid-file", || {
        std::fs::metadata(&incomplete).is_ok_and(|metadata| metadata.len() == STALL_AFTER_BYTES as u64)
    });
    first.kill_9();

    let second = DaemonProcess::start_with_hub(&scenario, None, Some(&target));
    wait_for_job_state(&scenario, &lost_job_id, "failed");
    assert_eq!(job_failure(&scenario.paths, &lost_job_id).unwrap().code, LOST_CODE);
    let run_id = execute_ok(&scenario.paths, "job.get", &json!({ "job_id": lost_job_id })).result["job"]["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let resent_job_id = wait_for_resent_job(&scenario, &run_id, &lost_job_id);
    wait_for_job_state(&scenario, &resent_job_id, "succeeded");

    check_resumed_transfer(&hub, &incomplete);
    check_lost_job_note(&scenario, &lost_job_id);
    check_resent_payload(&scenario, &resent_job_id);
    check_model_row(&scenario);
    second.stop(&scenario);
    drop(runtime);
    scenario.finish();
}

/// A safetensors file of one U8 tensor of patterned bytes, written by hand (this crate doesn't depend on
/// rastai-formats): the job's model hash (8.6) reads the weights as safetensors, so a file that isn't one has none.
fn weights_bytes() -> Vec<u8> {
    let data_bytes = WEIGHTS_BYTES - HEADER_SPACE_BYTES - 8;
    let mut header =
        format!(r#"{{"weights":{{"dtype":"U8","shape":[{data_bytes}],"data_offsets":[0,{data_bytes}]}}}}"#)
            .into_bytes();
    header.resize(HEADER_SPACE_BYTES, b' ');
    let mut bytes = (HEADER_SPACE_BYTES as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(&header);
    bytes.extend((0..data_bytes).map(|index| (index % 251) as u8));
    bytes
}

fn repository(weights: &[u8]) -> FakeRepo {
    let stalling_weights = FakeFile {
        drop_after: Some(STALL_AFTER_BYTES),
        stalls_at_drop: true,
        ..FakeFile::lfs(WEIGHTS, weights.to_vec())
    };
    FakeRepo {
        name: REPOSITORY.to_string(),
        commit: COMMIT.to_string(),
        files: vec![
            FakeFile::plain("config.json", br#"{"model_type": "llama"}"#.to_vec()),
            stalling_weights,
        ],
        gated: None,
    }
}

/// The run's other job, once the daemon has sent the download again.
fn wait_for_resent_job(scenario: &Scenario, run_id: &str, lost_job_id: &str) -> String {
    let mut resent = String::new();
    scenario.wait_until("the daemon to send the lost download again", || {
        let listed = execute_ok(&scenario.paths, "job.list", &json!({ "run_id": run_id }));
        let jobs = listed.result["jobs"].as_array().cloned().unwrap_or_default();
        for job in jobs {
            let job_id = job["job_id"].as_str().unwrap_or_default();
            if job_id != lost_job_id {
                resent = job_id.to_string();
            }
        }
        !resent.is_empty()
    });
    resent
}

/// The second answer for the weights was asked from where the first stalled, and the partial file is gone.
fn check_resumed_transfer(hub: &FakeHub, incomplete: &std::path::Path) {
    let requests = hub.file_requests(WEIGHTS);
    let resumed_from = format!("bytes={STALL_AFTER_BYTES}-");
    assert!(
        requests
            .iter()
            .any(|request| request.range.as_deref() == Some(resumed_from.as_str())),
        "no Range request from the stalled byte: {:?}",
        requests.iter().map(|request| request.range.clone()).collect::<Vec<_>>()
    );
    assert!(!incomplete.exists(), "{} is left behind", incomplete.display());
}

/// The lost job carries the resend's note (`diagnostic.reported`) in the daemon's log.
fn check_lost_job_note(scenario: &Scenario, lost_job_id: &str) {
    assert_catalog_code(RESENT_NOTE_CODE, "the resend's note");
    let mut codes = Vec::new();
    for record in read_log(&daemon_events_log_path(&scenario.paths)).records {
        if let Some(Payload::DiagnosticReported(reported)) = record.payload.and_then(|payload| payload.payload)
            && reported.subject_id == lost_job_id
        {
            codes.push(reported.diagnostic.unwrap().code);
        }
    }
    assert_eq!(codes, [RESENT_NOTE_CODE]);
}

/// The resent job's `download.finished` in the daemon's log: ok, and it says it didn't fetch every file (it resumed
/// the partial one), so the hash rule keeps a stored hash rather than moving it (contracts 4.4).
fn check_resent_payload(scenario: &Scenario, resent_job_id: &str) {
    let mut payloads = Vec::new();
    for record in read_log(&daemon_events_log_path(&scenario.paths)).records {
        if record.job_id != resent_job_id {
            continue;
        }
        if let Some(Payload::DownloadFinished(finished)) = record.payload.and_then(|payload| payload.payload) {
            payloads.push(finished);
        }
    }
    assert_eq!(payloads.len(), 1, "{payloads:?}");
    assert!(payloads[0].ok);
    assert!(
        !payloads[0].fetched_every_file,
        "the resumed download fetched every file"
    );
}

/// One `models` row for the commit, with a model hash, from a download that reused the partial file.
fn check_model_row(scenario: &Scenario) {
    let model_ref = format!("hf:{REPOSITORY}@{COMMIT}");
    let listed = execute_ok(&scenario.paths, "model.list", &json!({}));
    let models: Vec<Value> = listed.result["models"].as_array().cloned().unwrap_or_default();
    assert_eq!(models.len(), 1, "{models:?}");
    assert_eq!(models[0]["model_ref"], model_ref);
    assert!(models[0]["model_hash"].as_str().unwrap().starts_with("blake3:"));
    let rows = table_rows(&scenario.paths, "models");
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0].iter().any(|column| unquoted(column) == model_ref),
        "{:?}",
        rows[0]
    );
}
