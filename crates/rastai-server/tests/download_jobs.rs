//! A download from the daemon's side (contracts 4.4, "A download from the daemon's side"; 6.6 `model.download` step
//! 8; 8.2 `models`; M2-19 part A), without the Hub: `download.finished` is checked and written before the job's end
//! and indexed into `models` by the hash rule, with `RRS-M2010` when a stored hash stays; a cancel the node took ends
//! `cancelled`; a lost download is sent again at most 3 times and never while the same download runs elsewhere; an
//! overlapping download is held; and a node's jobs are listed before anything launches on it.
//!
//! The jobs that really run on the embedded node ask for `headers_only`, which the node fails at once with
//! `RRS-N0004` without reaching any host, so no test here talks to the Hub.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use rastai_core::paths::{DataPaths, daemon_events_log_path, run_job_spec_path};
use rastai_proto::common::v1::{Diagnostic, JobState};
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{DownloadFinished, EventRecord};
use rastai_proto::node::v1::{JobInfo, JobKind, JobSpec};
use rastai_server::nodes::node_links::link_is_ready_for_launches;
use rastai_server::nodes::reconcile::{
    CANCELLED_BEFORE_THE_END_REASON, SnapshotScope, apply_job_snapshot, list_jobs_of_waiting_nodes,
    record_download_stopping,
};
use rastai_server::scheduler::downloads::{
    PlannedDownload, plan_of_run, read_download_spec, record_download_finished, resubmit_lost_downloads,
    submit_download, write_download_spec,
};
use rastai_server::scheduler::placement::node_is_ready;
use rastai_server::scheduler::queue::wake_scheduler;
use rastai_server::server_state::Server;
use rastai_store::event_log::reader::{FrameRead, open_event_log, read_next_frame};
use rastai_store::index::models::get_model;
use rastai_store::index::reads::open_index_reader;
use rastai_store::index::runs::{JobFilter, JobRow, get_job, list_jobs};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;

use common::{remove_test_folder, start_test_daemon, stop_test_daemon, test_paths};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const REPOSITORY: &str = "acme/Tiny";
/// A node the daemon doesn't know, so the scheduler never launches a job queued for it.
const ELSEWHERE_NODE_ID: &str = "node_elsewhere";
const WAIT_STEP: Duration = Duration::from_millis(50);
const END_WAIT: Duration = Duration::from_secs(20);
/// How long a held job is watched to stay queued while the scheduler makes its passes.
const HELD_WATCH: Duration = Duration::from_secs(2);
/// The letters that end the limit test's four job ids.
const LIMIT_JOB_LETTERS: [char; 4] = ['H', 'J', 'K', 'M'];
const FULL_PLAN: PlannedDownload = PlannedDownload {
    size_bytes: 100,
    download_bytes: 100,
};

/// A run id the node takes (its id check, contracts 9.1), ending in `letter`.
fn run_id(letter: char) -> String {
    format!("run_01JA2B3C4D5E6F7G8H9J0K1M2{letter}")
}

fn job_id(letter: char) -> String {
    format!("job_01JA2B3C4D5E6F7G8H9J0K1M2{letter}")
}

async fn wait_until(limit: Duration, what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < limit, "{what} didn't happen within {limit:?}");
        tokio::time::sleep(WAIT_STEP).await;
    }
}

/// A download spec on `run_id` for these files; `headers_only` makes the node fail it at once (`RRS-N0004`).
fn download_spec(run_id: &str, files: &[&str]) -> JobSpec {
    let names: Vec<String> = files.iter().map(|name| format!(r#"{{"name":"{name}"}}"#)).collect();
    JobSpec {
        run_id: run_id.to_string(),
        kind: JobKind::Download as i32,
        arguments_json: format!(
            r#"{{"model_ref":"{REPOSITORY}","revision":"main","commit":"{COMMIT}","files":[{}],"headers_only":true}}"#,
            names.join(",")
        ),
        ..JobSpec::default()
    }
}

fn finished(hash_digit: char, fetched_every_file: bool) -> DownloadFinished {
    DownloadFinished {
        model_ref: REPOSITORY.to_string(),
        revision: COMMIT.to_string(),
        ok: true,
        model_hash: format!("blake3:{}", hash_digit.to_string().repeat(64)),
        size_bytes: 100,
        diagnostic: None,
        license: "mit".to_string(),
        gated: false,
        fetched_every_file,
    }
}

fn job_row(server: &Server, job_id: &str) -> JobRow {
    let reader = open_index_reader(&server.store.index_readers).unwrap();
    get_job(&reader, job_id).unwrap().unwrap()
}

fn run_jobs(server: &Server, run_id: &str) -> Vec<JobRow> {
    let reader = open_index_reader(&server.store.index_readers).unwrap();
    let filter = JobFilter {
        run_id: run_id.to_string(),
        ..JobFilter::default()
    };
    list_jobs(&reader, &filter).unwrap()
}

fn stored_hash(server: &Server) -> Option<String> {
    let reader = open_index_reader(&server.store.index_readers).unwrap();
    let model_ref = format!("hf:{REPOSITORY}@{COMMIT}");
    get_model(&reader, &model_ref).unwrap().map(|row| row.model_hash)
}

/// The daemon log's records, in order.
fn logged_records(paths: &DataPaths) -> Vec<EventRecord> {
    let mut reader = open_event_log(&daemon_events_log_path(paths)).unwrap();
    let mut records = Vec::new();
    while let FrameRead::Record(record) = read_next_frame(&mut reader).unwrap() {
        records.push(record);
    }
    records
}

/// The event types the daemon log holds about one job, in order.
fn logged_types_of(paths: &DataPaths, job_id: &str) -> Vec<String> {
    logged_records(paths)
        .into_iter()
        .filter(|record| record.job_id == job_id)
        .map(|record| record.event_type)
        .collect()
}

/// The codes of the `diagnostic.reported` records about `subject_id`.
fn reported_codes(paths: &DataPaths, subject_id: &str) -> Vec<String> {
    let mut codes = Vec::new();
    for record in logged_records(paths) {
        if let Some(Payload::DiagnosticReported(reported)) = record.payload.and_then(|payload| payload.payload)
            && reported.subject_id == subject_id
        {
            codes.push(reported.diagnostic.unwrap().code);
        }
    }
    codes
}

/// The node's report of the job's end, with its `download.finished`.
fn ended(job_id: &str, state: JobState, payload: Option<DownloadFinished>, code: &str) -> JobInfo {
    JobInfo {
        job_id: job_id.to_string(),
        state: state as i32,
        download_finished: payload,
        last_error: (!code.is_empty()).then(|| Diagnostic {
            code: code.to_string(),
            ..Diagnostic::default()
        }),
        ..JobInfo::default()
    }
}

async fn report(server: &Arc<Server>, node_id: &str, jobs: Vec<JobInfo>) {
    apply_job_snapshot(server, node_id, &jobs, SnapshotScope::TheseJobs).await;
}

/// A download job on `node_id` written as the resubmission pass finds it: its spec and its row, in `state`.
async fn write_download_row(server: &Server, spec: &JobSpec, node_id: &str, state: &str, code: &str) {
    write_download_spec(&server.paths, spec).unwrap();
    let row = JobRow {
        job_id: spec.job_id.clone(),
        run_id: spec.run_id.clone(),
        node_id: node_id.to_string(),
        kind: "download".to_string(),
        state: state.to_string(),
        pid: None,
        process_group_id: None,
        exit_code: None,
        error_code: code.to_string(),
    };
    write_index(&server.store.index, IndexWrite::UpsertJob(row))
        .await
        .unwrap();
}

/// Keeps the scheduler loop's passes off while a test writes rows that are only meaningful together. Every pass
/// (`resubmit_lost_downloads` and the launches) takes `Scheduler.launch_lock` first, and the loop runs one right after
/// it lists a node's jobs, the moment `wait_for_ready_node` returns; a pass between two of a test's writes would act
/// on half a scenario (a run with one of its four lost jobs is under the limit, and is sent again).
async fn hold_scheduler_passes(server: &Server) -> tokio::sync::MutexGuard<'_, ()> {
    server.scheduler.launch_lock.lock().await
}

async fn wait_for_ready_node(server: &Arc<Server>, node_id: &str) {
    let ready_server = server.clone();
    let node = node_id.to_string();
    wait_until(END_WAIT, "the node's job list", move || {
        link_is_ready_for_launches(&ready_server, &node)
    })
    .await;
}

// Contracts 4.4: the payload is written as `download.finished` before the job's final state, `models` gets its row,
// and a report of the same end again records nothing more.
#[tokio::test(flavor = "multi_thread")]
async fn download_finished_is_written_before_the_end_and_once() {
    let paths = test_paths("dl-finished");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let job_id = submit_download(
        &server,
        download_spec(&run_id('A'), &["a"]),
        ELSEWHERE_NODE_ID,
        FULL_PLAN,
    )
    .await
    .unwrap();
    let end = ended(&job_id, JobState::Succeeded, Some(finished('a', true)), "");
    report(&server, ELSEWHERE_NODE_ID, vec![end.clone()]).await;
    report(&server, ELSEWHERE_NODE_ID, vec![end]).await;

    assert_eq!(job_row(&server, &job_id).state, "succeeded");
    assert_eq!(
        logged_types_of(&paths, &job_id),
        ["download.finished", "job.state_changed"]
    );
    assert_eq!(stored_hash(&server), Some(format!("blake3:{}", "a".repeat(64))));
    // A daemon killed between the two records writes download.finished again from the next report: the upsert is
    // the same row.
    let row = job_row(&server, &job_id);
    record_download_finished(&server, &row, &finished('a', true)).await;
    assert_eq!(stored_hash(&server), Some(format!("blake3:{}", "a".repeat(64))));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4, "The payload is untrusted": a payload that fails its check is not written and no models row comes
// from it, but the job's end still is.
#[tokio::test(flavor = "multi_thread")]
async fn a_payload_that_fails_its_check_is_not_written() {
    let paths = test_paths("dl-payload");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let job_id = submit_download(
        &server,
        download_spec(&run_id('B'), &["a"]),
        ELSEWHERE_NODE_ID,
        FULL_PLAN,
    )
    .await
    .unwrap();
    let other_repository = DownloadFinished {
        model_ref: "acme/Other".to_string(),
        ..finished('a', true)
    };
    report(
        &server,
        ELSEWHERE_NODE_ID,
        vec![ended(&job_id, JobState::Succeeded, Some(other_repository), "")],
    )
    .await;
    assert_eq!(job_row(&server, &job_id).state, "succeeded");
    assert_eq!(logged_types_of(&paths, &job_id), ["job.state_changed"]);
    assert_eq!(stored_hash(&server), None);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 8.2's hash rule: a partial download's different hash doesn't replace the stored one and gets the warning
// RRS-M2010 first; a download that fetched every file (by a plan that found nothing cached) replaces it.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_hash_moves_only_for_a_download_that_fetched_every_file() {
    let paths = test_paths("dl-hash");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let first = submit_download(
        &server,
        download_spec(&run_id('C'), &["a"]),
        ELSEWHERE_NODE_ID,
        FULL_PLAN,
    )
    .await
    .unwrap();
    report(
        &server,
        ELSEWHERE_NODE_ID,
        vec![ended(&first, JobState::Succeeded, Some(finished('a', true)), "")],
    )
    .await;
    let partly_cached = PlannedDownload {
        size_bytes: 100,
        download_bytes: 40,
    };
    let second = submit_download(
        &server,
        download_spec(&run_id('D'), &["a"]),
        ELSEWHERE_NODE_ID,
        partly_cached,
    )
    .await
    .unwrap();
    // The node claims it fetched every file, but the plan found some cached: not trusted.
    report(
        &server,
        ELSEWHERE_NODE_ID,
        vec![ended(&second, JobState::Succeeded, Some(finished('b', true)), "")],
    )
    .await;
    assert_eq!(stored_hash(&server), Some(format!("blake3:{}", "a".repeat(64))));
    assert_eq!(reported_codes(&paths, &second), ["RRS-M2010"]);
    assert_eq!(
        logged_types_of(&paths, &second),
        ["diagnostic.reported", "download.finished", "job.state_changed"]
    );
    let third = submit_download(
        &server,
        download_spec(&run_id('E'), &["a"]),
        ELSEWHERE_NODE_ID,
        FULL_PLAN,
    )
    .await
    .unwrap();
    report(
        &server,
        ELSEWHERE_NODE_ID,
        vec![ended(&third, JobState::Succeeded, Some(finished('c', true)), "")],
    )
    .await;
    assert_eq!(stored_hash(&server), Some(format!("blake3:{}", "c".repeat(64))));
    assert!(reported_codes(&paths, &third).is_empty());
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4, "A cancel is recorded once the node has taken it": running → stopping, then the node's RRS-J3007 is
// recorded `cancelled` with the reason and no diagnostic, and the pass never sends it again. A row that isn't a
// running download doesn't move.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_the_node_took_ends_cancelled_and_is_never_resent() {
    let paths = test_paths("dl-cancel");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let job_id = submit_download(
        &server,
        download_spec(&run_id('F'), &["a"]),
        ELSEWHERE_NODE_ID,
        FULL_PLAN,
    )
    .await
    .unwrap();
    assert_eq!(
        record_download_stopping(&server, &job_id).await.as_deref(),
        Some("queued")
    );
    report(
        &server,
        ELSEWHERE_NODE_ID,
        vec![ended(&job_id, JobState::Running, None, "")],
    )
    .await;
    assert_eq!(
        record_download_stopping(&server, &job_id).await.as_deref(),
        Some("stopping")
    );
    report(
        &server,
        ELSEWHERE_NODE_ID,
        vec![ended(&job_id, JobState::Failed, None, "RRS-J3007")],
    )
    .await;
    let row = job_row(&server, &job_id);
    assert_eq!((row.state.as_str(), row.error_code.as_str()), ("cancelled", ""));
    let last = logged_records(&paths)
        .into_iter()
        .rev()
        .find(|record| record.job_id == job_id);
    let Some(Payload::JobStateChanged(change)) = last.and_then(|record| record.payload).and_then(|p| p.payload) else {
        panic!("the cancel's record");
    };
    assert_eq!(change.reason, CANCELLED_BEFORE_THE_END_REASON);
    assert_eq!(change.diagnostic, None);
    resubmit_lost_downloads(&server).await;
    assert_eq!(run_jobs(&server, &run_id('F')).len(), 1);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4, "Resubmission after a node restart": a download lost with its node is sent again with a new job id
// in job_spec.json, a queued row and the note RRS-J3004 about the lost job; the new job runs on the embedded node.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_download_is_sent_again_with_a_note() {
    let paths = test_paths("dl-resend");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let lost = JobSpec {
        job_id: job_id('A'),
        ..download_spec(&run_id('G'), &["a"])
    };
    let passes_held = hold_scheduler_passes(&server).await;
    write_download_row(&server, &lost, &node_id, "failed", "RRS-J3007").await;
    drop(passes_held);
    resubmit_lost_downloads(&server).await;

    let spec = read_download_spec(&server.paths, &run_id('G')).unwrap();
    assert_ne!(spec.job_id, job_id('A'));
    assert_eq!(reported_codes(&paths, &job_id('A')), ["RRS-J3004"]);
    // The new job runs and fails at once on its headers_only request: not lost, so never sent again.
    let ended_server = server.clone();
    let new_job_id = spec.job_id.clone();
    wait_until(END_WAIT, "the resent job's end", move || {
        job_row(&ended_server, &new_job_id).state == "failed"
    })
    .await;
    assert_eq!(job_row(&server, &spec.job_id).error_code, "RRS-N0004");
    resubmit_lost_downloads(&server).await;
    assert_eq!(run_jobs(&server, &run_id('G')).len(), 2);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The limit (a run holds at most 4 jobs), the match on another run, and a node whose jobs aren't listed each keep a
// lost download as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_download_waits_or_stays_failed_when_the_rules_say_so() {
    let paths = test_paths("dl-no-resend");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let passes_held = hold_scheduler_passes(&server).await;
    for letter in LIMIT_JOB_LETTERS {
        let spec = JobSpec {
            job_id: job_id(letter),
            ..download_spec(&run_id('H'), &["a"])
        };
        write_download_row(&server, &spec, &node_id, "failed", "RRS-J3007").await;
    }
    // The same download (repository, commit, file set) live on another run.
    let live = JobSpec {
        job_id: job_id('B'),
        ..download_spec(&run_id('J'), &["b"])
    };
    write_download_row(&server, &live, &node_id, "running", "").await;
    let matched = JobSpec {
        job_id: job_id('C'),
        ..download_spec(&run_id('K'), &["b"])
    };
    write_download_row(&server, &matched, &node_id, "failed", "RRS-J3002").await;
    // A node the daemon has no link to is never ready.
    let unlisted = JobSpec {
        job_id: job_id('D'),
        ..download_spec(&run_id('M'), &["c"])
    };
    write_download_row(&server, &unlisted, ELSEWHERE_NODE_ID, "failed", "RRS-J3007").await;
    drop(passes_held);
    resubmit_lost_downloads(&server).await;

    assert_eq!(run_jobs(&server, &run_id('H')).len(), 4, "past the limit");
    assert_eq!(run_jobs(&server, &run_id('K')).len(), 1, "matched elsewhere");
    assert_eq!(run_jobs(&server, &run_id('M')).len(), 1, "node not ready");
    assert!(reported_codes(&paths, &job_id(LIMIT_JOB_LETTERS[3])).is_empty());
    // Once the match has ended, the next pass sends the lost one again.
    report(
        &server,
        &node_id,
        vec![ended(&job_id('B'), JobState::Cancelled, None, "")],
    )
    .await;
    resubmit_lost_downloads(&server).await;
    assert_eq!(run_jobs(&server, &run_id('K')).len(), 2);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4: a crash after job_spec.json names the new job and before its row: the pass writes the row and the
// note for it, and adds no other job.
#[tokio::test(flavor = "multi_thread")]
async fn a_resend_cut_after_its_spec_is_finished_by_the_next_pass() {
    let paths = test_paths("dl-resend-cut");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let lost = JobSpec {
        job_id: job_id('E'),
        ..download_spec(&run_id('N'), &["a"])
    };
    let passes_held = hold_scheduler_passes(&server).await;
    write_download_row(&server, &lost, &node_id, "failed", "RRS-J3007").await;
    let rewritten = JobSpec {
        job_id: job_id('F'),
        ..lost
    };
    write_download_spec(&server.paths, &rewritten).unwrap();
    drop(passes_held);
    resubmit_lost_downloads(&server).await;
    let jobs = run_jobs(&server, &run_id('N'));
    assert_eq!(jobs.len(), 2);
    assert!(jobs.iter().any(|row| row.job_id == job_id('F')));
    assert_eq!(reported_codes(&paths, &job_id('E')), ["RRS-J3004"]);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// 6.6 step 8: a queued download waits while an overlapping one is active; one that shares no file launches. Once the
// holder ends, the held job launches on the next pass.
#[tokio::test(flavor = "multi_thread")]
async fn an_overlapping_download_is_held_until_the_active_one_ends() {
    let paths = test_paths("dl-hold");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let holder = JobSpec {
        job_id: job_id('G'),
        ..download_spec(&run_id('P'), &["shared.safetensors", "a.json"])
    };
    let passes_held = hold_scheduler_passes(&server).await;
    write_download_row(&server, &holder, &node_id, "running", "").await;
    drop(passes_held);
    let held = submit_download(
        &server,
        download_spec(&run_id('Q'), &["shared.safetensors"]),
        &node_id,
        FULL_PLAN,
    )
    .await
    .unwrap();
    let free = submit_download(
        &server,
        download_spec(&run_id('R'), &["other.json"]),
        &node_id,
        FULL_PLAN,
    )
    .await
    .unwrap();
    let free_server = server.clone();
    let free_id = free.clone();
    wait_until(END_WAIT, "the free job's end", move || {
        job_row(&free_server, &free_id).state == "failed"
    })
    .await;
    tokio::time::sleep(HELD_WATCH).await;
    assert_eq!(job_row(&server, &held).state, "queued");

    report(
        &server,
        &node_id,
        vec![ended(&job_id('G'), JobState::Cancelled, None, "")],
    )
    .await;
    wake_scheduler(&server);
    let held_server = server.clone();
    let held_id = held.clone();
    wait_until(END_WAIT, "the held job's launch", move || {
        job_row(&held_server, &held_id).state == "failed"
    })
    .await;
    assert_eq!(job_row(&server, &held).error_code, "RRS-N0004");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.4, "The node's jobs are listed first": a connected node whose ListJobs isn't recorded takes no launch;
// the scheduler's pass lists it and then it does.
#[tokio::test(flavor = "multi_thread")]
async fn a_node_takes_launches_only_after_its_jobs_are_listed() {
    let paths = test_paths("dl-gate");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    // Held, so the loop's own pass doesn't list the node between the reset and the checks.
    let passes_held = hold_scheduler_passes(&server).await;
    {
        let mut links = server.nodes.links.lock().unwrap();
        links[0].jobs_listed = false;
    }
    assert!(!link_is_ready_for_launches(&server, &node_id));
    // The launches and the resends ask placement, which must hold the same gate, not only "connected".
    assert!(!node_is_ready(&server, &node_id));
    list_jobs_of_waiting_nodes(&server).await;
    assert!(link_is_ready_for_launches(&server, &node_id));
    assert!(node_is_ready(&server, &node_id));
    drop(passes_held);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The plan is the run's: a resent job keeps its run's plan, and the plan goes once the run is over (contracts 4.4).
#[tokio::test(flavor = "multi_thread")]
async fn a_run_keeps_its_plan_across_a_resend_and_drops_it_at_its_end() {
    let paths = test_paths("dl-plan");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let passes_held = hold_scheduler_passes(&server).await;
    let first = submit_download(&server, download_spec(&run_id('S'), &["a"]), &node_id, FULL_PLAN)
        .await
        .unwrap();
    // The first job is lost with its node before it ever launched.
    let lost = read_download_spec(&server.paths, &run_id('S')).unwrap();
    write_download_row(&server, &lost, &node_id, "failed", "RRS-J3007").await;
    drop(passes_held);
    resubmit_lost_downloads(&server).await;
    let resent = read_download_spec(&server.paths, &run_id('S')).unwrap().job_id;
    assert_ne!(resent, first);
    assert_eq!(plan_of_run(&server, &run_id('S')), Some(FULL_PLAN));
    // The resent job runs and fails with RRS-N0004: the run is over, and the next pass forgets its plan.
    let ended_server = server.clone();
    let resent_id = resent.clone();
    wait_until(END_WAIT, "the resent job's end", move || {
        job_row(&ended_server, &resent_id).state == "failed"
    })
    .await;
    resubmit_lost_downloads(&server).await;
    assert_eq!(plan_of_run(&server, &run_id('S')), None);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// A queued download whose job_spec.json names another job, or that has no job_spec.json, is failed with RRS-C0002
// and never sent to its node (a sent one would end RRS-N0004).
#[tokio::test(flavor = "multi_thread")]
async fn a_download_whose_spec_is_another_jobs_or_missing_is_never_sent() {
    let paths = test_paths("dl-spec-other");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let passes_held = hold_scheduler_passes(&server).await;
    let renamed = submit_download(&server, download_spec(&run_id('T'), &["a"]), &node_id, FULL_PLAN)
        .await
        .unwrap();
    let other = JobSpec {
        job_id: job_id('T'),
        ..read_download_spec(&server.paths, &run_id('T')).unwrap()
    };
    write_download_spec(&server.paths, &other).unwrap();
    let unspecified = submit_download(&server, download_spec(&run_id('U'), &["b"]), &node_id, FULL_PLAN)
        .await
        .unwrap();
    std::fs::remove_file(run_job_spec_path(&server.paths, &run_id('U'))).unwrap();
    drop(passes_held);
    wake_scheduler(&server);
    for job in [renamed, unspecified] {
        let ended_server = server.clone();
        let ended_id = job.clone();
        wait_until(END_WAIT, "the unlaunchable job's end", move || {
            job_row(&ended_server, &ended_id).state == "failed"
        })
        .await;
        assert_eq!(job_row(&server, &job).error_code, "RRS-C0002", "{job}");
    }
    // Nothing more comes of either run: the other job named by the spec gets no row.
    resubmit_lost_downloads(&server).await;
    assert_eq!(run_jobs(&server, &run_id('T')).len(), 1);
    assert_eq!(run_jobs(&server, &run_id('U')).len(), 1);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// A job_spec.json without any row of its run is never sent: the resubmission pass starts from rows, never from specs.
#[tokio::test(flavor = "multi_thread")]
async fn a_spec_without_a_row_is_never_sent() {
    let paths = test_paths("dl-spec-alone");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let node_id = running.embedded_node.node_id.clone();
    wait_for_ready_node(&server, &node_id).await;
    let alone = JobSpec {
        job_id: job_id('V'),
        ..download_spec(&run_id('V'), &["a"])
    };
    write_download_spec(&server.paths, &alone).unwrap();
    resubmit_lost_downloads(&server).await;
    wake_scheduler(&server);
    tokio::time::sleep(HELD_WATCH).await;
    assert!(run_jobs(&server, &run_id('V')).is_empty());
    assert!(logged_types_of(&paths, &job_id('V')).is_empty());
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}
