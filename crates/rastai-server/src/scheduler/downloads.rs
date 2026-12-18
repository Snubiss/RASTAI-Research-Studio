//! A download from the daemon's side (contracts 4.4, "A download from the daemon's side"; 6.6 `model.download` step 8;
//! M2-19): its spec file, its submit, the hold for overlapping downloads, the check of its `download.finished` and the
//! `models` hash rule's warning, and the resubmission after its node restarted.
//!
//! - **`job_spec.json`.** A download has no `run.json`: its run folder holds the `JobSpec` of its current job, written
//!   atomically before the job's `jobs` row. The launch reads it back and refuses one that names another job
//!   (`RRS-C0002`). The download writes no `runs` row, no `events.log` and starts no run tail.
//! - **The plan in memory.** `submit_download` keeps the plan's `size_bytes` and `download_bytes` beside the run id
//!   while this daemon runs; the payload check reads them (`check_download_finished`). A run has at most one live job
//!   and a resend keeps its spec, so the resent job keeps the plan. The plan is forgotten once the run is over: every
//!   row final and nothing left to send again (`resubmit_lost_downloads`).
//! - **The hold** (`download_is_held`). A queued download waits while an overlapping download (same node, repository
//!   and commit, a file in common) is `starting`, `running` or `stopping`, or is `queued` with a job id that sorts
//!   first as bytes. The launch checks it under `Scheduler.launch_lock`. When the index can't be read the hold can't
//!   be judged, and the job is held: waiting one pass costs nothing, while launching it could run two transfers into
//!   the same blob, the very thing the hold is for.
//! - **`download.finished`** is checked whole before it is written (`check_download_finished`); a payload that fails
//!   is logged by field name and gets no record. A hash that differs from the stored one and won't replace it gets the
//!   warning `RRS-M2010` first. The caller holds `Scheduler.job_state_lock` and writes the job's final state after.
//! - **Resubmission** (`resubmit_lost_downloads`): a run's current job that failed with `RRS-J3007` or `RRS-J3002`
//!   is sent again with a new id, at most 3 times, never while the same download runs on another run, and never on a
//!   node whose job list isn't recorded yet. No clock and no id order decides.

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::sync::{Mutex, PoisonError};

use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::paths::{DataPaths, run_job_spec_path};
use rastai_core::proto_json::{job_spec_from_json, job_spec_to_json};
use rastai_core::states::{job_kind_name, job_state_name, parse_job_state};
use rastai_core::wire::diagnostic_to_proto;
use rastai_diag::catalog::find_entry;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_warn;
use rastai_formats::commands::model::ModelDownloadArgs;
use rastai_formats::commands::parse_arguments;
use rastai_node::hf_account::clean_license;
use rastai_proto::common::v1::JobState;
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{DiagnosticReported, DownloadFinished, EventPayload, EventRecord};
use rastai_proto::node::v1::{JobKind, JobSpec};
use rastai_store::config_files::write_config_file;
use rastai_store::error::store_error_diagnostic;
use rastai_store::index::models::get_model;
use rastai_store::index::reads::open_index_reader;
use rastai_store::index::runs::{JobFilter, JobRow, list_jobs};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;

use crate::commands::context::{core_failure, store_failure};
use crate::events::daemon_events::record_daemon_event;
use crate::scheduler::placement::node_is_ready;
use crate::scheduler::queue::{queued_job_row, wake_scheduler};
use crate::server_state::Server;

/// The job kind of a download, as `jobs.kind` holds it.
pub const DOWNLOAD_KIND: &str = "download";
/// A download is sent at most this many times on its own after its first job: a run holds at most 4 jobs (contracts
/// 4.4, "Resubmission after a node restart").
pub const DOWNLOAD_RESEND_LIMIT: usize = 3;
/// The most bytes of a `job_spec.json` the daemon reads (contracts 8.2).
pub const JOB_SPEC_READ_LIMIT_BYTES: usize = 1024 * 1024;
/// The `size_bytes` a payload may claim once the plan is gone (after a daemon restart): 2^50, 1 PiB (contracts 4.4).
pub const DOWNLOAD_SIZE_LIMIT_WITHOUT_PLAN: u64 = 1 << 50;
/// The most bytes of each text of a payload's diagnostic: its `message`, where the catalog puts its `{reason}`
/// (contracts 4.4), and likewise its `path` and fix fields, which reach the daemon log too.
const DIAGNOSTIC_REASON_LIMIT_BYTES: usize = 4 * 1024;
const MODEL_DOWNLOAD_COMMAND_ID: &str = "model.download";
const DOWNLOAD_FINISHED_EVENT: &str = "download.finished";
const DIAGNOSTIC_REPORTED_EVENT: &str = "diagnostic.reported";
const MODEL_HASH_PREFIX: &str = "blake3:";
const MODEL_HASH_HEX_DIGITS: usize = 64;
const COMMIT_HEX_DIGITS: usize = 40;
const HF_MODEL_REF_PREFIX: &str = "hf:";
const CODE_INVALID_SPEC: &str = "RRS-C0002";
const CODE_RESUBMITTED: &str = "RRS-J3004";
const CODE_LOST_WITH_NODE: &str = "RRS-J3007";
const CODE_GONE_WITHOUT_RECORD: &str = "RRS-J3002";
const CODE_HASH_KEPT: &str = "RRS-M2010";
const EXPECTED_JOB_SPEC: &str = "the JobSpec of this run's download job, at most 1 MiB";
/// The live states of a download: the hold and the match look only at these.
const LIVE_DOWNLOAD_STATES: &[JobState] = &[
    JobState::Queued,
    JobState::Starting,
    JobState::Running,
    JobState::Stopping,
];
/// The states of an overlapping download that hold a queued one by (a).
const ACTIVE_DOWNLOAD_STATES: &[JobState] = &[JobState::Starting, JobState::Running, JobState::Stopping];

/// What the plan of a download found, kept beside its run id while this daemon runs (contracts 4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedDownload {
    pub size_bytes: u64,
    pub download_bytes: u64,
}

/// The plans of this daemon's downloads, by run id. A `std::sync::Mutex`, never held across an `.await`.
#[derive(Debug, Default)]
pub struct DownloadPlans {
    pub plans: Mutex<HashMap<String, PlannedDownload>>,
}

// ---- job_spec.json ----

/// Writes the download's `runs/<run_id>/job_spec.json`: the spec as protobuf JSON and nothing else, atomically.
#[allow(
    clippy::result_large_err,
    reason = "the house error is the catalog Diagnostic, returned whole to the command that reports it"
)]
pub fn write_download_spec(paths: &DataPaths, spec: &JobSpec) -> Result<(), Diagnostic> {
    let bytes = serde_json::to_vec_pretty(&job_spec_to_json(spec)).map_err(|error| invalid_spec(&error.to_string()))?;
    write_config_file(&run_job_spec_path(paths, &spec.run_id), &bytes).map_err(|error| store_error_diagnostic(&error))
}

/// The spec of the download run's current job, read within `JOB_SPEC_READ_LIMIT_BYTES`. It must be a download of
/// this run with a job id (`RRS-C0002` otherwise).
#[allow(
    clippy::result_large_err,
    reason = "the house error is the catalog Diagnostic, returned whole to the command that reports it"
)]
pub fn read_download_spec(paths: &DataPaths, run_id: &str) -> Result<JobSpec, Diagnostic> {
    let path = run_job_spec_path(paths, run_id);
    let file = std::fs::File::open(&path).map_err(|error| invalid_spec(&format!("{}: {error}", path.display())))?;
    let mut bytes = Vec::new();
    let limit = (JOB_SPEC_READ_LIMIT_BYTES + 1) as u64;
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|error| invalid_spec(&format!("{}: {error}", path.display())))?;
    if bytes.len() > JOB_SPEC_READ_LIMIT_BYTES {
        return Err(invalid_spec("a file larger than 1 MiB"));
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| invalid_spec(&error.to_string()))?;
    let spec = job_spec_from_json(&value).map_err(|reason| invalid_spec(&reason))?;
    if spec.kind() != JobKind::Download || spec.run_id != run_id || spec.job_id.is_empty() {
        return Err(invalid_spec("a spec of another run, kind or no job"));
    }
    Ok(spec)
}

fn invalid_spec(found: &str) -> Diagnostic {
    diagnostic(CODE_INVALID_SPEC, &[("found", found), ("expected", EXPECTED_JOB_SPEC)])
}

// ---- Submit ----

/// Records a new download job `queued` on `node_id` and returns its id: a new job id into `spec`, then
/// `job_spec.json`, then the row (contracts 4.4). The plan is kept for the payload check.
pub async fn submit_download(
    server: &Server,
    mut spec: JobSpec,
    node_id: &str,
    plan: PlannedDownload,
) -> Result<String, Vec<Diagnostic>> {
    spec.job_id = new_id(IdPrefix::Job).map_err(|error| core_failure(&error))?;
    write_download_spec(&server.paths, &spec).map_err(|problem| vec![problem])?;
    write_index(
        &server.store.index,
        IndexWrite::UpsertJob(queued_job_row(&spec, node_id)),
    )
    .await
    .map_err(|error| store_failure(&error))?;
    remember_plan(server, &spec.run_id, plan);
    wake_scheduler(server);
    Ok(spec.job_id)
}

fn remember_plan(server: &Server, run_id: &str, plan: PlannedDownload) {
    let mut plans = server
        .scheduler
        .downloads
        .plans
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    plans.insert(run_id.to_string(), plan);
}

/// The plan this daemon made for the download run, while it still holds it.
pub fn plan_of_run(server: &Server, run_id: &str) -> Option<PlannedDownload> {
    let plans = server
        .scheduler
        .downloads
        .plans
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    plans.get(run_id).copied()
}

fn forget_plan(server: &Server, run_id: &str) {
    let mut plans = server
        .scheduler
        .downloads
        .plans
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    plans.remove(run_id);
}

// ---- The same download, and overlapping ones (6.6 step 8) ----

/// What two downloads are compared by: the repository (exact), the commit and the set of file names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadIdentity {
    pub repository: String,
    pub commit: String,
    pub files: BTreeSet<String>,
}

/// The identity a download spec names; `None` for arguments that aren't a `model.download`'s.
pub fn download_identity(spec: &JobSpec) -> Option<DownloadIdentity> {
    let arguments: ModelDownloadArgs = parse_arguments(MODEL_DOWNLOAD_COMMAND_ID, &spec.arguments_json).ok()?;
    Some(DownloadIdentity {
        repository: arguments.model_ref,
        commit: arguments.commit,
        files: arguments.files.into_iter().map(|file| file.name).collect(),
    })
}

/// Two downloads overlap when they fetch the same repository at the same commit and share a file name. An empty file
/// set is the whole listing, which overlaps every subset.
pub fn downloads_overlap(first: &DownloadIdentity, second: &DownloadIdentity) -> bool {
    if first.repository != second.repository || first.commit != second.commit {
        return false;
    }
    if first.files.is_empty() || second.files.is_empty() {
        return true;
    }
    first.files.intersection(&second.files).next().is_some()
}

/// A live download on the node, with its identity from its run's `job_spec.json`.
struct LiveDownload {
    row: JobRow,
    identity: DownloadIdentity,
}

/// The node's live downloads whose spec names them as their run's current job.
fn live_downloads(server: &Server, node_id: &str) -> Result<Vec<LiveDownload>, Vec<Diagnostic>> {
    let reader = open_index_reader(&server.store.index_readers).map_err(|error| store_failure(&error))?;
    let filter = JobFilter {
        node_id: node_id.to_string(),
        ..JobFilter::default()
    };
    let rows = list_jobs(&reader, &filter).map_err(|error| store_failure(&error))?;
    let mut live = Vec::new();
    for row in rows {
        let state = parse_job_state(&row.state).unwrap_or(JobState::Unspecified);
        if row.kind != DOWNLOAD_KIND || !LIVE_DOWNLOAD_STATES.contains(&state) {
            continue;
        }
        let Ok(spec) = read_download_spec(&server.paths, &row.run_id) else {
            continue;
        };
        if spec.job_id != row.job_id {
            continue;
        }
        if let Some(identity) = download_identity(&spec) {
            live.push(LiveDownload { row, identity });
        }
    }
    Ok(live)
}

/// The id of a live download on the node that fetches the same download (6.6 step 8), outside `except_run_id`.
pub fn live_matching_download(
    server: &Server,
    node_id: &str,
    identity: &DownloadIdentity,
    except_run_id: &str,
) -> Result<Option<String>, Vec<Diagnostic>> {
    let found = live_downloads(server, node_id)?
        .into_iter()
        .find(|live| live.row.run_id != except_run_id && &live.identity == identity);
    Ok(found.map(|live| live.row.job_id))
}

/// Whether the queued download is held (6.6 step 8): an overlapping download is active, or an overlapping queued one
/// has a job id that sorts first as bytes. A spec that can't be read holds nothing; the launch then fails the job. An
/// index that can't be read holds it (see the top).
pub fn download_is_held(server: &Server, job: &JobRow) -> bool {
    let Ok(spec) = read_download_spec(&server.paths, &job.run_id) else {
        return false;
    };
    let Some(identity) = download_identity(&spec) else {
        return false;
    };
    held_by(job, &identity, live_downloads(server, &job.node_id))
}

/// The hold given the node's live downloads, or the index error that kept them from being read: that error holds
/// the job (see the top), and is logged so the reason a download waits shows in the daemon log.
fn held_by(job: &JobRow, identity: &DownloadIdentity, live: Result<Vec<LiveDownload>, Vec<Diagnostic>>) -> bool {
    match live {
        Ok(live) => live.iter().any(|other| holds(job, identity, other)),
        Err(problems) => {
            let code = problems
                .first()
                .map(|problem| problem.code.as_str())
                .unwrap_or_default();
            log_warn(
                "a queued download is held: the index couldn't be read to judge its overlap",
                &[("job_id", &job.job_id), ("code", code)],
            );
            true
        }
    }
}

fn holds(job: &JobRow, identity: &DownloadIdentity, other: &LiveDownload) -> bool {
    if other.row.job_id == job.job_id || !downloads_overlap(identity, &other.identity) {
        return false;
    }
    let state = parse_job_state(&other.row.state).unwrap_or(JobState::Unspecified);
    if ACTIVE_DOWNLOAD_STATES.contains(&state) {
        return true;
    }
    state == JobState::Queued && other.row.job_id.as_bytes() < job.job_id.as_bytes()
}

// ---- download.finished ----

/// Which payload field failed its check: named in the warning, never with its value.
pub type FailedField = &'static str;

/// The payload as it may be recorded, or the field that failed (contracts 4.4, "The payload is untrusted"). `plan` is
/// this daemon's plan for the job, if it still has it. The license comes back cleaned and cut, and
/// `fetched_every_file` true only with `ok` and a plan that found nothing of the repository in the cache.
pub fn check_download_finished(
    spec: &JobSpec,
    plan: Option<PlannedDownload>,
    finished: &DownloadFinished,
) -> Result<DownloadFinished, FailedField> {
    let identity = download_identity(spec).ok_or("model_ref")?;
    if finished.model_ref != identity.repository {
        return Err("model_ref");
    }
    if finished.ok && !revision_is_the_commit(&finished.revision, &identity.commit) {
        return Err("revision");
    }
    if !finished.model_hash.is_empty() && !is_model_hash(&finished.model_hash) {
        return Err("model_hash");
    }
    let size_limit = plan.map_or(DOWNLOAD_SIZE_LIMIT_WITHOUT_PLAN, |plan| plan.size_bytes);
    if finished.size_bytes > size_limit {
        return Err("size_bytes");
    }
    if let Some(note) = &finished.diagnostic
        && (find_entry(&note.code).is_none() || !note_texts_are_bounded(note))
    {
        return Err("diagnostic");
    }
    let nothing_cached = plan.is_some_and(|plan| plan.download_bytes == plan.size_bytes);
    Ok(DownloadFinished {
        license: clean_license(&finished.license),
        fetched_every_file: finished.fetched_every_file && finished.ok && nothing_cached,
        ..finished.clone()
    })
}

/// Every text of the note within `DIAGNOSTIC_REASON_LIMIT_BYTES`.
fn note_texts_are_bounded(note: &rastai_proto::common::v1::Diagnostic) -> bool {
    [
        &note.message,
        &note.path,
        &note.fix_text,
        &note.fix_command_id,
        &note.fix_arguments_json,
    ]
    .iter()
    .all(|text| text.len() <= DIAGNOSTIC_REASON_LIMIT_BYTES)
}

/// On `ok`, the revision is the spec's commit; a spec from before M2-19 has none, and then any 40-hex commit.
fn revision_is_the_commit(revision: &str, commit: &str) -> bool {
    if !commit.is_empty() {
        return revision == commit;
    }
    revision.len() == COMMIT_HEX_DIGITS && revision.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_model_hash(text: &str) -> bool {
    let Some(hex) = text.strip_prefix(MODEL_HASH_PREFIX) else {
        return false;
    };
    hex.len() == MODEL_HASH_HEX_DIGITS && hex.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Records the job's `download.finished` (contracts 4.4): checked whole first, with `RRS-M2010` before it when the
/// stored hash stays. The caller holds `Scheduler.job_state_lock` and records the job's final state next.
pub async fn record_download_finished(server: &Server, row: &JobRow, finished: &DownloadFinished) {
    let spec = match read_download_spec(&server.paths, &row.run_id) {
        Ok(spec) if spec.job_id == row.job_id => spec,
        _ => {
            log_warn(
                "a download.finished has no spec of its job to be checked against; not recorded",
                &[("job_id", &row.job_id)],
            );
            return;
        }
    };
    let checked = match check_download_finished(&spec, plan_of_run(server, &row.run_id), finished) {
        Ok(checked) => checked,
        Err(field) => {
            log_warn(
                "a download.finished failed its check; not recorded",
                &[("job_id", &row.job_id), ("field", field)],
            );
            return;
        }
    };
    if let Some(kept) = stored_hash_kept(server, &checked) {
        report_kept_hash(server, row, &checked, &kept).await;
    }
    let record = EventRecord {
        run_id: row.run_id.clone(),
        job_id: row.job_id.clone(),
        event_type: DOWNLOAD_FINISHED_EVENT.to_string(),
        payload: Some(EventPayload {
            payload: Some(Payload::DownloadFinished(checked)),
        }),
        ..EventRecord::default()
    };
    if let Err(error) = record_daemon_event(server, record).await {
        log_warn("a download.finished couldn't be recorded", &[("code", error.code())]);
    }
}

/// The stored hash when 8.2's rule keeps it over a differing one this record brings: a non-empty stored hash, a
/// non-empty different new one, and a download that didn't fetch every file.
fn stored_hash_kept(server: &Server, finished: &DownloadFinished) -> Option<String> {
    if !finished.ok || finished.model_hash.is_empty() || finished.fetched_every_file {
        return None;
    }
    let reader = open_index_reader(&server.store.index_readers).ok()?;
    let model_ref = format!("{HF_MODEL_REF_PREFIX}{}@{}", finished.model_ref, finished.revision);
    let stored = get_model(&reader, &model_ref).ok().flatten()?;
    let differs = !stored.model_hash.is_empty() && stored.model_hash != finished.model_hash;
    differs.then_some(stored.model_hash)
}

async fn report_kept_hash(server: &Server, row: &JobRow, finished: &DownloadFinished, stored: &str) {
    let model_ref = format!("{HF_MODEL_REF_PREFIX}{}@{}", finished.model_ref, finished.revision);
    let values = [
        ("model_ref", model_ref.as_str()),
        ("found_hash", finished.model_hash.as_str()),
        ("model_hash", stored),
    ];
    report_diagnostic(server, row, &diagnostic(CODE_HASH_KEPT, &values)).await;
}

/// A `diagnostic.reported` about the job in the daemon log.
async fn report_diagnostic(server: &Server, row: &JobRow, problem: &Diagnostic) {
    let reported = DiagnosticReported {
        diagnostic: Some(diagnostic_to_proto(problem)),
        subject_id: row.job_id.clone(),
    };
    let record = EventRecord {
        run_id: row.run_id.clone(),
        job_id: row.job_id.clone(),
        event_type: DIAGNOSTIC_REPORTED_EVENT.to_string(),
        payload: Some(EventPayload {
            payload: Some(Payload::DiagnosticReported(reported)),
        }),
        ..EventRecord::default()
    };
    if let Err(error) = record_daemon_event(server, record).await {
        log_warn(
            "a job's diagnostic couldn't be recorded",
            &[("job_id", &row.job_id), ("code", error.code())],
        );
    }
}

// ---- Resubmission after a node restart ----

/// One pass of 4.4's resubmission: every run with a `download` row is looked at under `Scheduler.launch_lock` and
/// then `Scheduler.job_state_lock`, and its lost current job is sent again when the rules allow.
pub async fn resubmit_lost_downloads(server: &Server) {
    let _launching = server.scheduler.launch_lock.lock().await;
    let _held = server.scheduler.job_state_lock.lock().await;
    let Ok(runs) = download_runs(server) else {
        return;
    };
    for rows in runs.values() {
        resubmit_if_lost(server, rows).await;
    }
}

/// Every run that has a `download` row, with all its rows, newest first.
fn download_runs(server: &Server) -> Result<HashMap<String, Vec<JobRow>>, Vec<Diagnostic>> {
    let reader = open_index_reader(&server.store.index_readers).map_err(|error| store_failure(&error))?;
    let rows = list_jobs(&reader, &JobFilter::default()).map_err(|error| store_failure(&error))?;
    let download_run_ids: BTreeSet<String> = rows
        .iter()
        .filter(|row| row.kind == DOWNLOAD_KIND && !row.run_id.is_empty())
        .map(|row| row.run_id.clone())
        .collect();
    let mut runs: HashMap<String, Vec<JobRow>> = HashMap::new();
    for row in rows {
        if download_run_ids.contains(&row.run_id) {
            runs.entry(row.run_id.clone()).or_default().push(row);
        }
    }
    Ok(runs)
}

/// What the pass does for one run (see `resubmit_lost_downloads`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resubmission {
    /// Nothing to do.
    Nothing,
    /// Steps (1), (2) and (3): the lost job is the run's current one.
    Resend { lost_job_id: String },
    /// Steps (2) and (3) only: `job_spec.json` already names the new job, which has no row (a crash after (1)).
    FinishResend { lost_job_id: String },
}

/// The decision for one run from its rows (newest first) and the job its spec names; no clock and no id order. The
/// node's readiness and the match on another run are checked by the caller.
pub fn resubmission_for(rows: &[JobRow], spec_job_id: &str) -> Resubmission {
    if !every_row_final(rows) {
        return Resubmission::Nothing;
    }
    match rows.iter().find(|row| row.job_id == spec_job_id) {
        Some(current) if is_lost_download(current) && rows.len() <= DOWNLOAD_RESEND_LIMIT => Resubmission::Resend {
            lost_job_id: current.job_id.clone(),
        },
        Some(_) => Resubmission::Nothing,
        None => match rows.iter().find(|row| is_lost_download(row)) {
            Some(lost) => Resubmission::FinishResend {
                lost_job_id: lost.job_id.clone(),
            },
            None => Resubmission::Nothing,
        },
    }
}

fn every_row_final(rows: &[JobRow]) -> bool {
    rows.iter()
        .all(|row| parse_job_state(&row.state).is_some_and(rastai_core::states::is_terminal_job_state))
}

/// A download that failed with its node (`RRS-J3007`) or vanished from a full snapshot (`RRS-J3002`).
fn is_lost_download(row: &JobRow) -> bool {
    row.state == job_state_name(JobState::Failed)
        && (row.error_code == CODE_LOST_WITH_NODE || row.error_code == CODE_GONE_WITHOUT_RECORD)
}

async fn resubmit_if_lost(server: &Server, rows: &[JobRow]) {
    let Some(newest) = rows.first() else {
        return;
    };
    let Ok(mut spec) = read_download_spec(&server.paths, &newest.run_id) else {
        forget_plan_of_ended_run(server, rows);
        return;
    };
    let node_id = newest.node_id.clone();
    let lost_job_id = match resubmission_for(rows, &spec.job_id) {
        Resubmission::Nothing => {
            forget_plan_of_ended_run(server, rows);
            return;
        }
        Resubmission::FinishResend { lost_job_id } => lost_job_id,
        Resubmission::Resend { lost_job_id } => {
            if !node_is_ready(server, &node_id) || matched_elsewhere(server, &node_id, &spec) {
                return;
            }
            let Ok(new_job_id) = new_id(IdPrefix::Job) else {
                return;
            };
            spec.job_id = new_job_id;
            if let Err(problem) = write_download_spec(&server.paths, &spec) {
                log_warn(
                    "a lost download's spec couldn't be rewritten",
                    &[("code", &problem.code)],
                );
                return;
            }
            lost_job_id
        }
    };
    finish_resend(server, &spec, &node_id, &lost_job_id).await;
}

/// A run whose rows are all final and that won't be sent again is over: its plan goes.
fn forget_plan_of_ended_run(server: &Server, rows: &[JobRow]) {
    if let Some(newest) = rows.first()
        && every_row_final(rows)
    {
        forget_plan(server, &newest.run_id);
    }
}

/// The same download live on another run of the node holds the resend (4.4).
fn matched_elsewhere(server: &Server, node_id: &str, spec: &JobSpec) -> bool {
    let Some(identity) = download_identity(spec) else {
        return true;
    };
    !matches!(
        live_matching_download(server, node_id, &identity, &spec.run_id),
        Ok(None)
    )
}

/// Steps (2) and (3): the new job's `queued` row, then the info `RRS-J3004` about the lost job.
async fn finish_resend(server: &Server, spec: &JobSpec, node_id: &str, lost_job_id: &str) {
    let row = queued_job_row(spec, node_id);
    if let Err(error) = write_index(&server.store.index, IndexWrite::UpsertJob(row)).await {
        log_warn(
            "a lost download's new job couldn't be written",
            &[("code", error.code())],
        );
        return;
    }
    let lost = JobRow {
        job_id: lost_job_id.to_string(),
        run_id: spec.run_id.clone(),
        node_id: node_id.to_string(),
        kind: job_kind_name(spec.kind),
        state: String::new(),
        pid: None,
        process_group_id: None,
        exit_code: None,
        error_code: String::new(),
    };
    report_diagnostic(server, &lost, &diagnostic(CODE_RESUBMITTED, &[("job_id", lost_job_id)])).await;
    wake_scheduler(server);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn spec_for(files: &[&str]) -> JobSpec {
        let names: Vec<String> = files.iter().map(|name| format!(r#"{{"name":"{name}"}}"#)).collect();
        JobSpec {
            job_id: "job_a".to_string(),
            run_id: "run_a".to_string(),
            kind: JobKind::Download as i32,
            arguments_json: format!(
                r#"{{"model_ref":"acme/Tiny","revision":"main","commit":"{COMMIT}","files":[{}]}}"#,
                names.join(",")
            ),
            ..JobSpec::default()
        }
    }

    fn finished_ok() -> DownloadFinished {
        DownloadFinished {
            model_ref: "acme/Tiny".to_string(),
            revision: COMMIT.to_string(),
            ok: true,
            model_hash: format!("blake3:{}", "a".repeat(64)),
            size_bytes: 100,
            diagnostic: None,
            license: "mit".to_string(),
            gated: false,
            fetched_every_file: true,
        }
    }

    fn row(job_id: &str, state: &str, code: &str) -> JobRow {
        JobRow {
            job_id: job_id.to_string(),
            run_id: "run_a".to_string(),
            node_id: "node_a".to_string(),
            kind: DOWNLOAD_KIND.to_string(),
            state: state.to_string(),
            pid: None,
            process_group_id: None,
            exit_code: None,
            error_code: code.to_string(),
        }
    }

    const FULL_PLAN: PlannedDownload = PlannedDownload {
        size_bytes: 100,
        download_bytes: 100,
    };

    // Contracts 4.4: each field is checked, and a failure names the field.
    #[test]
    fn the_payload_check_refuses_each_field_by_name() {
        let spec = spec_for(&["a"]);
        assert!(check_download_finished(&spec, Some(FULL_PLAN), &finished_ok()).is_ok());
        let cases: Vec<(FailedField, DownloadFinished)> = vec![
            (
                "model_ref",
                DownloadFinished {
                    model_ref: "acme/tiny".to_string(),
                    ..finished_ok()
                },
            ),
            (
                "revision",
                DownloadFinished {
                    revision: "main".to_string(),
                    ..finished_ok()
                },
            ),
            (
                "model_hash",
                DownloadFinished {
                    model_hash: format!("blake3:{}", "A".repeat(64)),
                    ..finished_ok()
                },
            ),
            (
                "model_hash",
                DownloadFinished {
                    model_hash: "sha256:00".to_string(),
                    ..finished_ok()
                },
            ),
            (
                "size_bytes",
                DownloadFinished {
                    size_bytes: 101,
                    ..finished_ok()
                },
            ),
        ];
        for (field, payload) in cases {
            assert_eq!(check_download_finished(&spec, Some(FULL_PLAN), &payload), Err(field));
        }
        // A failed download may name the revision it was asked for, and has no size limit past the plan's.
        let failed = DownloadFinished {
            ok: false,
            revision: "main".to_string(),
            ..finished_ok()
        };
        assert!(check_download_finished(&spec, Some(FULL_PLAN), &failed).is_ok());
    }

    // The note must be a catalog code with a message of at most 4 KiB.
    #[test]
    fn the_payload_check_refuses_an_unknown_or_long_note() {
        let spec = spec_for(&["a"]);
        let with_note = |code: &str, message_bytes: usize| DownloadFinished {
            diagnostic: Some(rastai_proto::common::v1::Diagnostic {
                code: code.to_string(),
                message: "x".repeat(message_bytes),
                ..Default::default()
            }),
            ..finished_ok()
        };
        assert!(check_download_finished(&spec, Some(FULL_PLAN), &with_note("RRS-N3010", 4096)).is_ok());
        for payload in [with_note("RRS-X9999", 0), with_note("RRS-N3010", 4097)] {
            assert_eq!(
                check_download_finished(&spec, Some(FULL_PLAN), &payload),
                Err("diagnostic")
            );
        }
    }

    // Each other text of the note is bounded the same way, so none carries a long node-written text into the log.
    #[test]
    fn the_payload_check_refuses_a_note_with_any_long_text() {
        let spec = spec_for(&["a"]);
        let long = "x".repeat(DIAGNOSTIC_REASON_LIMIT_BYTES + 1);
        let fits = "x".repeat(DIAGNOSTIC_REASON_LIMIT_BYTES);
        let note = |field: usize, text: &str| {
            let mut note = rastai_proto::common::v1::Diagnostic {
                code: "RRS-N3010".to_string(),
                ..Default::default()
            };
            let target = match field {
                0 => &mut note.path,
                1 => &mut note.fix_text,
                2 => &mut note.fix_command_id,
                _ => &mut note.fix_arguments_json,
            };
            text.clone_into(target);
            DownloadFinished {
                diagnostic: Some(note),
                ..finished_ok()
            }
        };
        for field in 0..4 {
            assert!(check_download_finished(&spec, Some(FULL_PLAN), &note(field, &fits)).is_ok());
            assert_eq!(
                check_download_finished(&spec, Some(FULL_PLAN), &note(field, &long)),
                Err("diagnostic"),
                "field {field}"
            );
        }
    }

    // Without the plan the size may be up to 2^50; fetched_every_file needs a plan that found nothing cached and ok.
    #[test]
    fn fetched_every_file_is_accepted_only_with_a_plan_that_found_nothing_cached() {
        let spec = spec_for(&["a"]);
        let large = DownloadFinished {
            size_bytes: 1 << 50,
            ..finished_ok()
        };
        let checked = check_download_finished(&spec, None, &large).unwrap();
        assert!(!checked.fetched_every_file, "no plan, no trust");
        let too_large = DownloadFinished {
            size_bytes: (1 << 50) + 1,
            ..finished_ok()
        };
        assert_eq!(check_download_finished(&spec, None, &too_large), Err("size_bytes"));
        let partly_cached = PlannedDownload {
            size_bytes: 100,
            download_bytes: 60,
        };
        assert!(
            !check_download_finished(&spec, Some(partly_cached), &finished_ok())
                .unwrap()
                .fetched_every_file
        );
        assert!(
            check_download_finished(&spec, Some(FULL_PLAN), &finished_ok())
                .unwrap()
                .fetched_every_file
        );
        let failed = DownloadFinished {
            ok: false,
            ..finished_ok()
        };
        assert!(
            !check_download_finished(&spec, Some(FULL_PLAN), &failed)
                .unwrap()
                .fetched_every_file
        );
        let bidi = DownloadFinished {
            license: "mit\u{202E}\u{7}".to_string(),
            ..finished_ok()
        };
        assert_eq!(
            check_download_finished(&spec, Some(FULL_PLAN), &bidi).unwrap().license,
            "mit"
        );
    }

    #[test]
    fn overlapping_downloads_share_a_file_at_one_commit() {
        let layer_5 = download_identity(&spec_for(&["layer_5.safetensors", "cfg.json"])).unwrap();
        let layer_12 = download_identity(&spec_for(&["layer_12.safetensors", "cfg.json"])).unwrap();
        let only_12 = download_identity(&spec_for(&["layer_12.safetensors"])).unwrap();
        let whole = download_identity(&spec_for(&[])).unwrap();
        assert!(downloads_overlap(&layer_5, &layer_12));
        assert!(!downloads_overlap(&layer_5, &only_12));
        assert!(downloads_overlap(&whole, &only_12));
        assert_ne!(layer_5, layer_12, "not the same download");
        let mut other_commit = layer_5.clone();
        other_commit.commit = "f".repeat(40);
        assert!(!downloads_overlap(&layer_5, &other_commit));
    }

    // The hold (6.6 step 8): active overlapping downloads hold; queued ones hold only with a smaller id; a lost or
    // final one never does.
    #[test]
    fn a_queued_download_is_held_by_an_active_or_an_earlier_queued_overlap() {
        let identity = download_identity(&spec_for(&["a"])).unwrap();
        let job = row("job_b", "queued", "");
        let other = |job_id: &str, state: &str| LiveDownload {
            row: row(job_id, state, ""),
            identity: identity.clone(),
        };
        for state in ["starting", "running", "stopping"] {
            assert!(holds(&job, &identity, &other("job_c", state)), "{state}");
        }
        assert!(holds(&job, &identity, &other("job_a", "queued")));
        assert!(!holds(&job, &identity, &other("job_c", "queued")));
        assert!(!holds(&job, &identity, &other("job_b", "running")), "itself");
        let elsewhere = LiveDownload {
            row: row("job_a", "running", ""),
            identity: download_identity(&spec_for(&["b"])).unwrap(),
        };
        assert!(!holds(&job, &identity, &elsewhere));
    }

    // The hold fails closed: when the index can't be read, the queued download waits rather than risk two transfers
    // into the same blob.
    #[test]
    fn a_queued_download_is_held_when_the_index_cant_be_read() {
        let identity = download_identity(&spec_for(&["a"])).unwrap();
        let job = row("job_b", "queued", "");
        let unreadable = vec![diagnostic("RRS-S0006", &[("reason", "the index couldn't be read")])];
        assert!(held_by(&job, &identity, Err(unreadable)));
        assert!(!held_by(&job, &identity, Ok(Vec::new())), "nothing live holds nothing");
    }

    // Contracts 4.4: a lost current job is resent while the run has fewer than 4 rows, after every row is final; a
    // spec naming a job with no row finishes the resend; a cancelled or otherwise failed job never is.
    #[test]
    fn a_lost_download_is_resent_at_most_three_times() {
        let lost = |job_id: &str| row(job_id, "failed", "RRS-J3007");
        let resend = |job_id: &str| Resubmission::Resend {
            lost_job_id: job_id.to_string(),
        };
        assert_eq!(resubmission_for(&[lost("job_1")], "job_1"), resend("job_1"));
        let three = [lost("job_3"), lost("job_2"), lost("job_1")];
        assert_eq!(resubmission_for(&three, "job_3"), resend("job_3"));
        let four = [lost("job_4"), lost("job_3"), lost("job_2"), lost("job_1")];
        assert_eq!(resubmission_for(&four, "job_4"), Resubmission::Nothing, "the limit");
        let vanished = row("job_1", "failed", "RRS-J3002");
        assert_eq!(resubmission_for(&[vanished], "job_1"), resend("job_1"));
        assert_eq!(
            resubmission_for(&[lost("job_1")], "job_2"),
            Resubmission::FinishResend {
                lost_job_id: "job_1".to_string()
            }
        );
        for other in [
            row("job_1", "cancelled", ""),
            row("job_1", "failed", "RRS-N3004"),
            row("job_1", "running", ""),
        ] {
            assert_eq!(resubmission_for(&[other], "job_1"), Resubmission::Nothing);
        }
        let live_other = [lost("job_2"), row("job_1", "running", "")];
        assert_eq!(
            resubmission_for(&live_other, "job_2"),
            Resubmission::Nothing,
            "every row must be final"
        );
    }

    #[test]
    fn a_spec_file_reads_back_and_refuses_another_run() {
        let root = std::env::temp_dir().join(format!("rsv-download-spec-{}", std::process::id()));
        let paths = DataPaths {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
            state: root.join("state"),
            runtime: root.join("runtime"),
        };
        let spec = spec_for(&["a"]);
        write_download_spec(&paths, &spec).unwrap();
        assert_eq!(read_download_spec(&paths, "run_a").unwrap(), spec);
        std::fs::create_dir_all(run_job_spec_path(&paths, "run_b").parent().unwrap()).unwrap();
        std::fs::copy(run_job_spec_path(&paths, "run_a"), run_job_spec_path(&paths, "run_b")).unwrap();
        assert_eq!(read_download_spec(&paths, "run_b").unwrap_err().code, CODE_INVALID_SPEC);
        std::fs::write(
            run_job_spec_path(&paths, "run_a"),
            vec![b' '; JOB_SPEC_READ_LIMIT_BYTES + 1],
        )
        .unwrap();
        assert_eq!(read_download_spec(&paths, "run_a").unwrap_err().code, CODE_INVALID_SPEC);
        let _ = std::fs::remove_dir_all(&root);
    }
}
