//! The node's half of the `doctor_selftest` job (contracts 4.4, "The `doctor_selftest` job"; layout:
//! rust-node-gateway-proto.md 7.4, "A `doctor_selftest` job's next launch"; platform flow 1.6).
//!
//! - **One job, one or more launches.** The first launch tests every GPU the node's environment pick can use. When a
//!   launch is killed by the watchdog or crashes with GPUs of the first list left without a verdict, the node starts
//!   the next launch for those GPUs (same job and run, a new job token); when every GPU has a verdict but the run has
//!   no `completed`, one last launch with an empty list writes it. A launch that gained no verdict ends the job, and
//!   nothing is launched after a cancel or a final run state. So a job has at most one launch per GPU plus one.
//! - **The watchdog** follows the run's log while a launch runs. It kills the launch's group when no GPU is in
//!   progress and nothing new was written for `SELF_TEST_START_TIMEOUT_SECONDS` (from the spawn to the first begun
//!   record, and from a verdict to the next begun record), or when a GPU's begun record isn't followed by its
//!   verdict within `SELF_TEST_GPU_TIMEOUT_SECONDS`. A cancel and the watchdog meet under the job table's lock.
//! - **The node's verdicts.** A launch the watchdog killed with a GPU in progress gives that GPU `RRS-H1003`; one that
//!   crashed or exited non-zero with a GPU in progress gives it `RRS-H1002`; with no GPU in progress no GPU is blamed.
//! - **Verdicts before the end.** When a launch ends, the worker link and process are cleared first (a cancel then
//!   finds no stale link or pid), the verdicts are applied to the live profile and written to
//!   `hardware_profile.json` (hardware_profile.rs), and only then is the next launch started or the job's final state
//!   recorded. A node restarted mid-job applies the log's verdicts (no GPU blamed) before it finalizes the job.
//! - **Between launches** the job stays `running` with no process; a `CANCEL`, `KILL` or `TERMINATE` then ends it
//!   `cancelled` before any next launch starts. `STOP`, `PAUSE`, `RESUME`, `CHECKPOINT_NOW` and `STEP` are never
//!   delivered to this kind (`RRS-J0004`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use rastai_core::paths::{hardware_profile_path, job_socket_path, run_dir, run_events_log_path};
use rastai_core::proto_json::hardware_fingerprint_to_json;
use rastai_core::time::now_unix_ms;
use rastai_core::wire::diagnostic_to_proto;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_warn;
use rastai_formats::hashing::hash_bytes;
use rastai_proto::common::v1::{JobState, ResourceRequest, RunState, SelfTestVerdict};
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::run_state_changed::State;
use rastai_proto::events::v1::{JobProgress, SelfTestStarted};
use rastai_proto::node::v1::live_event::Payload as LivePayload;
use rastai_proto::node::v1::{JobInfo, JobKind, JobSignal, JobSpec, LiveEvent};
use rastai_store::event_log::reader::{FrameRead, open_event_log, read_next_frame};
use tokio::process::Child;

use crate::environments::{is_usable_named_environment, node_environment_choice, ready_environment};
use crate::hardware_profile::{
    CurrentPick, ProfileFile, SelfTestSection, log_unusable_gpus, merge_verdicts, read_hardware_profile_file,
    self_test_gpu_indices, starting_profile, write_hardware_profile_file,
};
use crate::heartbeat::request_heartbeat;
use crate::jobs::exit_cause::{
    EXIT_CANCELLED, EXIT_OK, EXIT_PREEMPTED, ExitFacts, JobOutcome, NodeKill, ProcessExit, classify_exit,
    classify_vanished, exit_code_for_info, process_exit_from_status,
};
use crate::jobs::job_file::{JobFile, write_job_file};
use crate::jobs::signals::{ProcessIdentity, is_running_process};
use crate::jobs::spawn::{prepare_job_socket_folder, spawn_worker};
use crate::jobs::supervisor::{
    JobRecord, exit_facts, failed_outcome, find_record, find_record_mut, finish_job, first_job_file, job_has_ended,
    job_info, kill_job_group, lock_jobs, new_job_token, record_spawned_worker, record_token_hash, set_job_state,
    start_log_follower, vanished_facts, worker_launch_in,
};
use crate::live::publish_live_event;
use crate::node::{NodeState, current_hardware};
use crate::pause_points::pause_at;

/// The watchdog's clock with no GPU in progress: spawn to the first begun record, a verdict to the next (15.10).
pub const SELF_TEST_START_TIMEOUT_SECONDS: u64 = 120;
/// The watchdog's clock for one GPU: its begun record to its verdict (15.10).
pub const SELF_TEST_GPU_TIMEOUT_SECONDS: u64 = 60;
/// How often the watchdog reads the run's log. The log is a few dozen small records.
const WATCHDOG_POLL: Duration = Duration::from_millis(200);
/// The event types this file reads (contracts 7.3).
const SELF_TEST_STARTED: &str = "hardware.self_test_started";
const GPU_SELF_TEST_BEGUN: &str = "hardware.gpu_self_test_begun";
const GPU_SELF_TESTED: &str = "hardware.gpu_self_tested";
const RUN_STATE_CHANGED: &str = "run.state_changed";
/// `RRS-H1002`'s `{kernel}` for a GPU in progress when its worker died (contracts 4.4).
const CRASHED_KERNEL: &str = "its checks: the worker process died";
const CODE_GPU_TIMED_OUT: &str = "RRS-H1003";
const CODE_GPU_CRASHED: &str = "RRS-H1002";
/// The kill -9 matrix's point between the verdicts' apply and the job's final state (contracts 15.9).
const PAUSE_AFTER_VERDICTS_APPLIED: &str = "node.self_test.after_verdicts_applied";
/// How often the node looks at a reattached launch's process (layout 7.4: once a second).
const REATTACHED_PROCESS_POLL: Duration = Duration::from_secs(1);
/// The codes a worker's verdict may carry (contracts 4.4); any other is an unreadable verdict.
const WORKER_VERDICT_CODES: &[&str] = &["RRS-H1001", "RRS-H1002", "RRS-H1003", "RRS-H1004"];
/// The warning a GPU stays usable with (decode capture, M3).
const CODE_GPU_CAPTURE_FAILED: &str = "RRS-H1004";
const UNREADABLE_VERDICT_KERNEL: &str = "its checks: the worker's verdict wasn't one the node accepts";
/// How much of a worker verdict's message the node keeps.
const VERDICT_MESSAGE_MAX_CHARACTERS: usize = 512;
/// The bidirectional overrides and isolates, removed from untrusted text (as the bundle's text rules do).
const BIDI_OVERRIDES: &[char] = &[
    '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];
/// The run states after which no launch of the job may write anything (contracts 9.5).
const FINAL_RUN_STATES: &[RunState] = &[RunState::Completed, RunState::Failed, RunState::Cancelled];

/// The watchdog's two clocks. `default_self_test_times` gives the product's; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfTestTimes {
    pub start_timeout: Duration,
    pub gpu_timeout: Duration,
}

pub fn default_self_test_times() -> SelfTestTimes {
    SelfTestTimes {
        start_timeout: Duration::from_secs(SELF_TEST_START_TIMEOUT_SECONDS),
        gpu_timeout: Duration::from_secs(SELF_TEST_GPU_TIMEOUT_SECONDS),
    }
}

/// A `doctor_selftest` job's launches, kept in its `JobRecord`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelfTestJob {
    /// The first launch's GPUs, ascending: the ones the job gives a verdict to.
    pub first_gpu_indices: Vec<u32>,
    /// The current launch's GPUs, in order.
    pub launch_gpu_indices: Vec<u32>,
    pub environment_id: String,
    /// Empty for a developer-named environment folder.
    pub environment_lock_hash: String,
    pub environment_folder: PathBuf,
    /// Counts the launches; the watchdog and the register timer of an earlier launch stop when it moves on.
    pub launch_number: u32,
    /// The GPUs with a verdict from this job, the worker's or the node's.
    pub decided_gpu_indices: Vec<u32>,
    /// A `CANCEL`, `KILL` or `TERMINATE` was taken: no further launch starts.
    pub cancel_requested: bool,
    /// The first launch's start, which `JobInfo.started_unix_ms` keeps across launches.
    pub started_unix_ms: i64,
}

/// What `signal_job` does with a signal for this job.
pub enum SelfTestSignal {
    /// Not a `doctor_selftest` job: the usual path.
    NotSelfTest,
    /// Not delivered (`RRS-J0004`), with the reason.
    Refused(&'static str),
    /// The job has no launch running: it ends `cancelled` before any next launch.
    TakenBetweenLaunches,
    /// A launch runs: deliver it as for any job (the cancel is already noted).
    Deliver,
}

/// How a launch ended, as the node saw it.
enum LaunchEnd {
    /// The node's child exited.
    Exited(ProcessExit),
    /// A reattached process is gone: no exit code (the node isn't its parent).
    Vanished,
}

/// What a launch's end is decided from (`launch_facts`).
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchFacts {
    pub node_kill: Option<NodeKill>,
    /// It died with work unfinished: a signal, or an exit other than 0, 3 and 75; for a vanished process, gone
    /// without a final run state.
    pub crashed: bool,
    pub exited_ok: bool,
    pub last_run_state: Option<State>,
    /// What the job becomes if this launch is its last (`classify_exit`, or `classify_vanished`).
    pub outcome: JobOutcome,
    /// The exit code `JobInfo` takes at the job's end; None for a vanished process.
    pub exit_code: Option<i32>,
}

/// What the end of a launch leads to.
enum NextStep {
    Ended,
    Launch(Vec<u32>),
}

/// What the run's log holds of one `doctor_selftest` job's self-test records.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelfTestLog {
    pub started: Option<SelfTestStarted>,
    /// The GPUs of the begun records, in order.
    pub begun: Vec<u32>,
    /// The verdicts, in order, as written.
    pub verdicts: Vec<SelfTestVerdict>,
    pub completed: bool,
    /// How many begun and verdict records there are: the watchdog resets its clock when this grows.
    pub progress_records: usize,
    /// Self-test records whose payload doesn't decode as their type.
    pub undecodable_records: usize,
}

// ---- Admission ----

/// The node refuses a self-test spec with anything in the fields the daemon leaves empty (`RRS-J0001` naming the
/// field), and one whose environment pick isn't there (`RRS-N0004`), before any process starts (contracts 4.4).
pub fn self_test_spec_refusal(state: &NodeState, spec: &JobSpec) -> Option<Diagnostic> {
    if let Some(field) = filled_spec_field(spec) {
        let reason = format!("a doctor_selftest job's {field} must be empty");
        return Some(diagnostic(
            "RRS-J0001",
            &[("job_id", &spec.job_id), ("reason", &reason)],
        ));
    }
    if current_pick(state).is_none() {
        let backend = current_hardware(state).backend;
        let capability = format!("environment {backend}");
        return Some(diagnostic(
            "RRS-N0004",
            &[("node_id", &state.node_id), ("capability", &capability)],
        ));
    }
    None
}

/// The first field of the spec that the daemon must leave empty and didn't.
fn filled_spec_field(spec: &JobSpec) -> Option<&'static str> {
    let texts = [
        ("environment_id", &spec.environment_id),
        ("entry", &spec.entry),
        ("arguments_json", &spec.arguments_json),
        ("checkpoint_policy_json", &spec.checkpoint_policy_json),
        ("plugin_id", &spec.plugin_id),
        ("data_policy", &spec.data_policy),
    ];
    if let Some((field, _)) = texts.iter().find(|(_, value)| !value.is_empty()) {
        return Some(field);
    }
    if !spec.network_hosts.is_empty() {
        return Some("network_hosts");
    }
    let empty_resources = ResourceRequest::default();
    if spec
        .resources
        .as_ref()
        .is_some_and(|resources| *resources != empty_resources)
    {
        return Some("resources");
    }
    None
}

/// The environment the node's pick runs in now (the M2-19 rule): the uv folder of the bundle's lock when it is
/// ready, else a developer-named folder of that id; None when neither is there.
pub fn current_pick(state: &NodeState) -> Option<(CurrentPick, PathBuf)> {
    let environment_id = current_hardware(state).backend;
    if let Some((folder, lock_hash)) = ready_environment(state, &environment_id) {
        return Some((
            CurrentPick {
                environment_id,
                lock_hash,
            },
            folder,
        ));
    }
    let named = state
        .job_options
        .environments
        .iter()
        .filter(|environment| environment.environment_id == environment_id)
        .find(|environment| is_usable_named_environment(&environment.folder))?;
    let folder = named.folder.clone();
    let pick = CurrentPick {
        environment_id,
        lock_hash: String::new(),
    };
    Some((pick, folder))
}

// ---- Start-up ----

/// At node start, before reattach: the live profile takes the pick's `RRS-H4004` verdicts and the file's verdicts
/// that are still current (hardware_profile.rs), and each unusable GPU is logged.
pub fn load_self_test_verdicts(state: &NodeState) {
    let file = read_hardware_profile_file(&hardware_profile_path(&state.paths));
    let choice = node_environment_choice(state);
    let pick = current_pick(state).map(|(pick, _)| pick);
    let profile = starting_profile(current_hardware(state), &choice, &file, pick.as_ref());
    log_unusable_gpus(&profile);
    *state.hardware.lock().unwrap_or_else(PoisonError::into_inner) = profile;
    if let ProfileFile::Read(_) = file {
        request_heartbeat(state);
    }
}

// ---- The first launch ----

/// Starts an admitted `doctor_selftest` job: fills its GPUs from the pick, writes `job.json` and spawns the first
/// launch, then follows its launches in the background.
pub async fn launch_self_test_job(state: &Arc<NodeState>, mut spec: JobSpec) -> JobInfo {
    let job_id = spec.job_id.clone();
    let Some((pick, folder)) = current_pick(state) else {
        let reason = "its environment is gone".to_string();
        let failed = diagnostic("RRS-J0001", &[("job_id", &job_id), ("reason", &reason)]);
        finish_job(state, &job_id, failed_outcome(failed), None);
        return job_info(state, &job_id).unwrap_or_default();
    };
    let gpu_indices = self_test_gpu_indices(&current_hardware(state), &node_environment_choice(state));
    spec.resources = Some(ResourceRequest {
        gpu_indices: gpu_indices.clone(),
        ..ResourceRequest::default()
    });
    let job = SelfTestJob {
        first_gpu_indices: gpu_indices.clone(),
        launch_gpu_indices: gpu_indices,
        environment_id: pick.environment_id,
        environment_lock_hash: pick.lock_hash,
        environment_folder: folder,
        ..SelfTestJob::default()
    };
    enter_self_test_job(state, &spec, job);
    set_job_state(state, &job_id, JobState::Starting, "", None);
    match spawn_launch(state, &spec).await {
        Ok(child) => {
            note_first_start(state, &job_id);
            start_log_follower(state, &job_id);
            tokio::spawn(follow_launches(Arc::clone(state), job_id.clone(), child));
        }
        Err(reason) => {
            let failed = diagnostic("RRS-J0001", &[("job_id", &job_id), ("reason", &reason)]);
            finish_job(state, &job_id, failed_outcome(failed), None);
        }
    }
    job_info(state, &job_id).unwrap_or_default()
}

fn enter_self_test_job(state: &NodeState, spec: &JobSpec, job: SelfTestJob) {
    let mut table = lock_jobs(state);
    if let Some(record) = find_record_mut(&mut table, &spec.job_id) {
        record.spec = spec.clone();
        record.self_test = Some(job);
    }
}

/// Keeps the first launch's start as the job's: a later launch's spawn doesn't move it.
fn note_first_start(state: &NodeState, job_id: &str) {
    let mut table = lock_jobs(state);
    if let Some(record) = find_record_mut(&mut table, job_id) {
        let started = record.info.started_unix_ms;
        if let Some(job) = record.self_test.as_mut() {
            job.started_unix_ms = started;
        }
    }
}

/// One launch: a new token, `job.json` naming this launch's GPUs and environment, the spawn, and the process's
/// identity recorded (layout 7.4 steps 2 to 4).
async fn spawn_launch(state: &Arc<NodeState>, spec: &JobSpec) -> Result<Child, String> {
    let job = self_test_of(state, &spec.job_id).ok_or("the job is no longer in the table")?;
    let run_folder = run_dir(&state.paths, &spec.run_id);
    std::fs::create_dir_all(&run_folder)
        .map_err(|error| format!("the run folder {} can't be created: {error}", run_folder.display()))?;
    prepare_job_socket_folder(&job_socket_path(&state.paths, &spec.job_id))?;
    let job_token = new_job_token()?;
    let token_hash = hash_bytes(job_token.as_bytes());
    let mut job_file = first_job_file(state, spec, &token_hash);
    if let Some(info) = job_info(state, &spec.job_id) {
        job_file.state = rastai_core::states::job_state_name(info.state()).to_string();
    }
    job_file.environment_id = job.environment_id.clone();
    job_file.environment_lock_hash = job.environment_lock_hash.clone();
    write_job_file(&run_folder, &job_file)?;
    record_token_hash(state, &spec.job_id, &token_hash);
    let launch = worker_launch_in(state, spec, &job_token, &job_file, job.environment_folder.clone());
    let spawned = spawn_worker(&launch).await?;
    record_spawned_worker(state, &spec.job_id, &run_folder, job_file, spawned).await
}

// ---- Following the launches ----

/// Waits for each launch's exit, ends it (verdicts first), and starts the next one until the job ends.
async fn follow_launches(state: Arc<NodeState>, job_id: String, mut child: Child) {
    loop {
        let launch_number = self_test_of(&state, &job_id).map_or(0, |job| job.launch_number);
        let watchdog = tokio::spawn(watch_launch(Arc::clone(&state), job_id.clone(), launch_number));
        let register_timer = tokio::spawn(wait_for_register(Arc::clone(&state), job_id.clone(), launch_number));
        let exit = wait_for_exit(&mut child, &job_id).await;
        watchdog.abort();
        register_timer.abort();
        match end_launch_off_thread(&state, &job_id, LaunchEnd::Exited(exit)).await {
            Some(next_child) => child = next_child,
            None => return,
        }
    }
}

/// Ends the launch on a blocking thread (it reads the run's log and writes files) and starts the next one when the
/// decision is to go on. None when the job ended.
async fn end_launch_off_thread(state: &Arc<NodeState>, job_id: &str, end: LaunchEnd) -> Option<Child> {
    let ending_state = Arc::clone(state);
    let ending_job_id = job_id.to_string();
    let next = tokio::task::spawn_blocking(move || end_launch(&ending_state, &ending_job_id, end)).await;
    match next {
        Ok(NextStep::Launch(gpu_indices)) => start_next_launch(state, job_id, gpu_indices).await,
        Ok(NextStep::Ended) => None,
        Err(error) => {
            log_warn(
                "ending a self-test launch failed",
                &[("job_id", job_id), ("reason", &error.to_string())],
            );
            None
        }
    }
}

/// A launch a restarted node reattached: it isn't the node's child, so its end is seen by polling `/proc`. The
/// watchdog follows it with its clocks started again from the reattach, and its end goes through the same decision
/// as any launch's (contracts 4.4): a watchdog kill that gave a GPU its verdict starts the next launch.
async fn follow_reattached_launch(state: Arc<NodeState>, job_id: String, identity: ProcessIdentity) {
    let watchdog = tokio::spawn(watch_launch(Arc::clone(&state), job_id.clone(), 0));
    loop {
        tokio::time::sleep(REATTACHED_PROCESS_POLL).await;
        if job_has_ended(&state, &job_id) {
            watchdog.abort();
            return;
        }
        if !is_running_process(&identity) {
            break;
        }
    }
    watchdog.abort();
    if let Some(child) = end_launch_off_thread(&state, &job_id, LaunchEnd::Vanished).await {
        follow_launches(state, job_id, child).await;
    }
}
async fn wait_for_exit(child: &mut Child, job_id: &str) -> ProcessExit {
    match child.wait().await {
        Ok(status) => process_exit_from_status(status),
        Err(error) => {
            log_warn(
                "waiting for a self-test launch's process failed",
                &[("job_id", job_id), ("reason", &error.to_string())],
            );
            ProcessExit::Code(-1)
        }
    }
}

/// Starts the next launch for these GPUs, or ends the job `cancelled` when a cancel was taken meanwhile. None when
/// the job ended here. A cancel that lands while the process is being spawned kills it at once.
async fn start_next_launch(state: &Arc<NodeState>, job_id: &str, gpu_indices: Vec<u32>) -> Option<Child> {
    let spec = match begin_next_launch(state, job_id, gpu_indices) {
        Some(spec) => spec,
        None => {
            finish_job(state, job_id, cancelled_outcome(), None);
            return None;
        }
    };
    match spawn_launch(state, &spec).await {
        Ok(child) => {
            keep_first_start(state, job_id);
            if self_test_of(state, job_id).is_some_and(|job| job.cancel_requested) {
                let _ = kill_job_group(state, job_id, NodeKill::KillSignal).await;
            }
            Some(child)
        }
        Err(reason) => {
            let failed = diagnostic("RRS-J0001", &[("job_id", job_id), ("reason", &reason)]);
            finish_job(state, job_id, failed_outcome(failed), None);
            None
        }
    }
}

/// Under the job lock: None when a cancel was taken (no launch starts); else the next launch's spec, recorded.
pub(crate) fn begin_next_launch(state: &NodeState, job_id: &str, gpu_indices: Vec<u32>) -> Option<JobSpec> {
    let mut table = lock_jobs(state);
    let record = find_record_mut(&mut table, job_id)?;
    let job = record.self_test.as_mut()?;
    if job.cancel_requested {
        return None;
    }
    job.launch_number += 1;
    job.launch_gpu_indices = gpu_indices.clone();
    record.spec.resources = Some(ResourceRequest {
        gpu_indices,
        ..ResourceRequest::default()
    });
    Some(record.spec.clone())
}

fn keep_first_start(state: &NodeState, job_id: &str) {
    let mut table = lock_jobs(state);
    if let Some(record) = find_record_mut(&mut table, job_id) {
        let first = record.self_test.as_ref().map_or(0, |job| job.started_unix_ms);
        record.info.started_unix_ms = first;
    }
}

/// The per-launch `Register` deadline: a launch whose worker hasn't registered by then is killed, and, having gained
/// no verdict, ends the job with `RRS-J0002`.
async fn wait_for_register(state: Arc<NodeState>, job_id: String, launch_number: u32) {
    let timeout = state.job_options.worker_register_timeout;
    tokio::time::sleep(timeout).await;
    let unregistered = {
        let table = lock_jobs(&state);
        find_record(&table, &job_id).is_some_and(|record| {
            let same_launch = record
                .self_test
                .as_ref()
                .is_some_and(|job| job.launch_number == launch_number);
            same_launch && record.worker.is_none() && record.process.is_some()
        })
    };
    if unregistered {
        let kill = NodeKill::RegisterTimeout {
            timeout_seconds: timeout.as_secs(),
        };
        let _ = kill_job_group(&state, &job_id, kill).await;
    }
}

// ---- The watchdog ----

/// Follows the run's log while this launch runs and kills its group when one of the two clocks runs out (see the
/// top). It stops when the launch moves on or the job ends.
async fn watch_launch(state: Arc<NodeState>, job_id: String, launch_number: u32) {
    let Some(log_path) = job_info(&state, &job_id).map(|info| run_events_log_path(&state.paths, &info.run_id)) else {
        return;
    };
    let times = state.job_options.self_test;
    let launch_gpu_indices = self_test_of(&state, &job_id)
        .map(|job| job.launch_gpu_indices)
        .unwrap_or_default();
    let mut seen_records = listed_progress(&read_log_off_thread(&log_path, &job_id).await, &launch_gpu_indices);
    let mut clock = Instant::now();
    loop {
        tokio::time::sleep(WATCHDOG_POLL).await;
        let Some(job) = self_test_of(&state, &job_id) else {
            return;
        };
        if job.launch_number != launch_number {
            return;
        }
        let log = read_log_off_thread(&log_path, &job_id).await;
        let progress = listed_progress(&log, &job.launch_gpu_indices);
        if progress != seen_records {
            seen_records = progress;
            clock = Instant::now();
        }
        let in_progress = gpu_in_progress(&log, &job.launch_gpu_indices, &job.decided_gpu_indices);
        let limit = match in_progress {
            Some(_) => times.gpu_timeout,
            None => times.start_timeout,
        };
        if clock.elapsed() >= limit {
            kill_hung_launch(&state, &job_id).await;
            return;
        }
    }
}

async fn read_log_off_thread(log_path: &Path, job_id: &str) -> SelfTestLog {
    let path = log_path.to_path_buf();
    let job_id = job_id.to_string();
    tokio::task::spawn_blocking(move || read_self_test_log(&path, &job_id))
        .await
        .unwrap_or_default()
}

/// The watchdog's kill. Under the job lock a cancel taken first wins: the kill is then the cancel's own `KILL`.
async fn kill_hung_launch(state: &NodeState, job_id: &str) {
    let start_timeout_seconds = state.job_options.self_test.start_timeout.as_secs();
    let cause = {
        let table = lock_jobs(state);
        let cancelled = find_record(&table, job_id)
            .and_then(|record| record.self_test.as_ref())
            .is_some_and(|job| job.cancel_requested);
        watchdog_kill_cause(cancelled, start_timeout_seconds)
    };
    if let Err(reason) = kill_job_group(state, job_id, cause).await {
        log_warn(
            "the self-test watchdog couldn't kill a launch",
            &[("job_id", job_id), ("reason", &reason)],
        );
    }
}

/// A cancel taken first wins: the watchdog's kill is then the cancel's own `KILL`, and no GPU is blamed (4.4).
pub fn watchdog_kill_cause(cancel_requested: bool, start_timeout_seconds: u64) -> NodeKill {
    if cancel_requested {
        return NodeKill::KillSignal;
    }
    NodeKill::SelfTestWatchdog { start_timeout_seconds }
}
/// The begun and verdict records for GPUs this launch was given: only they restart the watchdog's clock (a record for
/// any other GPU is ignored, contracts 4.4).
pub fn listed_progress(log: &SelfTestLog, launch_gpu_indices: &[u32]) -> usize {
    let begun = log
        .begun
        .iter()
        .filter(|gpu_index| launch_gpu_indices.contains(gpu_index))
        .count();
    let verdicts = log
        .verdicts
        .iter()
        .filter(|verdict| launch_gpu_indices.contains(&verdict.gpu_index))
        .count();
    begun + verdicts
}

/// The GPU of the last begun record of this launch's list without a verdict; None between two GPUs.
pub fn gpu_in_progress(log: &SelfTestLog, launch_gpu_indices: &[u32], decided: &[u32]) -> Option<u32> {
    let last = log
        .begun
        .iter()
        .rev()
        .find(|gpu_index| launch_gpu_indices.contains(gpu_index) && !decided.contains(gpu_index))?;
    let has_verdict = log.verdicts.iter().any(|verdict| verdict.gpu_index == *last);
    if has_verdict { None } else { Some(*last) }
}

// ---- Reading the run's log ----

/// This job's self-test records in the run's log, read from the start up to a torn or corrupt frame. A missing log
/// has none.
pub fn read_self_test_log(event_log_path: &Path, job_id: &str) -> SelfTestLog {
    let mut log = SelfTestLog::default();
    let Ok(mut reader) = open_event_log(event_log_path) else {
        return log;
    };
    while let Ok(FrameRead::Record(record)) = read_next_frame(&mut reader) {
        if record.job_id != job_id {
            continue;
        }
        let payload = record.payload.and_then(|payload| payload.payload);
        note_record(&mut log, &record.event_type, payload);
    }
    log
}

fn note_record(log: &mut SelfTestLog, event_type: &str, payload: Option<Payload>) {
    match (event_type, payload) {
        (SELF_TEST_STARTED, Some(Payload::HardwareSelfTestStarted(started))) => {
            if log.started.is_none() {
                log.started = Some(started);
            }
        }
        (GPU_SELF_TEST_BEGUN, Some(Payload::HardwareGpuSelfTestBegun(begun))) => {
            log.begun.push(begun.gpu_index);
            log.progress_records += 1;
        }
        (GPU_SELF_TESTED, Some(Payload::HardwareGpuSelfTested(verdict))) => {
            log.verdicts.push(verdict);
            log.progress_records += 1;
        }
        (RUN_STATE_CHANGED, Some(Payload::RunStateChanged(change))) => {
            log.completed = change.state == Some(State::RunState(RunState::Completed as i32));
        }
        (SELF_TEST_STARTED | GPU_SELF_TEST_BEGUN | GPU_SELF_TESTED, _) => log.undecodable_records += 1,
        _ => {}
    }
}

// ---- The end of a launch ----

/// Ends one launch (see the top): facts first, then the link and process cleared, the verdicts applied, and then
/// either the next launch or the job's final state.
fn end_launch(state: &NodeState, job_id: &str, end: LaunchEnd) -> NextStep {
    let Some(facts) = launch_facts(state, job_id, end) else {
        return NextStep::Ended;
    };
    let Some(job) = self_test_of(state, job_id) else {
        finish_job(state, job_id, facts.outcome.clone(), facts.exit_code);
        return NextStep::Ended;
    };
    let log = read_job_log(state, job_id);
    let in_progress = gpu_in_progress(&log, &job.launch_gpu_indices, &job.decided_gpu_indices);
    let gpu_timeout_seconds = state.job_options.self_test.gpu_timeout.as_secs();
    let blamed = node_verdict(&facts, in_progress, job.cancel_requested, gpu_timeout_seconds);
    let mut verdicts = launch_verdicts(job_id, &log, &job);
    verdicts.extend(blamed.clone());
    let job = clear_launch(state, job_id, &verdicts).unwrap_or(job);
    apply_self_test_verdicts(state, job_id, &job, &log, verdicts.clone());
    match launch_end(&facts, &job, &log, !verdicts.is_empty()) {
        Some(outcome) => {
            pause_at(PAUSE_AFTER_VERDICTS_APPLIED);
            finish_job(state, job_id, outcome, facts.exit_code);
            NextStep::Ended
        }
        None => {
            let remaining = remaining_gpus(&job);
            publish_relaunch_progress(state, job_id, &job, blamed.as_ref(), &remaining);
            NextStep::Launch(remaining)
        }
    }
}

/// A child's exit as the facts a launch's end is decided from.
pub fn facts_of_exit(facts: &ExitFacts) -> LaunchFacts {
    let exit = facts.exit;
    let ended_cleanly = matches!(exit, ProcessExit::Code(EXIT_OK | EXIT_CANCELLED | EXIT_PREEMPTED));
    LaunchFacts {
        node_kill: facts.node_kill,
        crashed: !ended_cleanly,
        exited_ok: exit == ProcessExit::Code(EXIT_OK),
        last_run_state: facts.run_log.last_run_state,
        outcome: classify_exit(facts),
        exit_code: Some(exit_code_for_info(exit)),
    }
}

/// What the end of one launch is decided from, whether the node saw its exit (its child) or only saw it gone (a
/// reattached process, no exit code).
fn launch_facts(state: &NodeState, job_id: &str, end: LaunchEnd) -> Option<LaunchFacts> {
    match end {
        LaunchEnd::Exited(exit) => exit_facts(state, job_id, exit).map(|facts| facts_of_exit(&facts)),
        LaunchEnd::Vanished => {
            let facts = vanished_facts(state, job_id)?;
            let last_run_state = facts.run_log.last_run_state;
            Some(LaunchFacts {
                node_kill: facts.node_kill,
                crashed: !run_state_is_final(last_run_state),
                exited_ok: false,
                last_run_state,
                outcome: classify_vanished(&facts),
                exit_code: None,
            })
        }
    }
}
fn read_job_log(state: &NodeState, job_id: &str) -> SelfTestLog {
    match job_info(state, job_id) {
        Some(info) => read_self_test_log(&run_events_log_path(&state.paths, &info.run_id), job_id),
        None => SelfTestLog::default(),
    }
}

/// The node's own verdict for the GPU in progress: `RRS-H1003` after the watchdog's kill, `RRS-H1002` after a crash
/// or a non-zero exit. None with no GPU in progress, after a cancel, or after the node's other kills.
pub fn node_verdict(
    facts: &LaunchFacts,
    in_progress: Option<u32>,
    cancel_requested: bool,
    gpu_timeout_seconds: u64,
) -> Option<SelfTestVerdict> {
    let gpu_index = in_progress?;
    let index = gpu_index.to_string();
    if let Some(NodeKill::SelfTestWatchdog { .. }) = facts.node_kill {
        let seconds = gpu_timeout_seconds.to_string();
        let timed_out = diagnostic(
            CODE_GPU_TIMED_OUT,
            &[("gpu_index", &index), ("budget_seconds", &seconds)],
        );
        return Some(unusable_verdict(gpu_index, &timed_out));
    }
    if cancel_requested || facts.node_kill.is_some() || !facts.crashed {
        return None;
    }
    let crashed = diagnostic(CODE_GPU_CRASHED, &[("gpu_index", &index), ("kernel", CRASHED_KERNEL)]);
    Some(unusable_verdict(gpu_index, &crashed))
}
fn unusable_verdict(gpu_index: u32, found: &Diagnostic) -> SelfTestVerdict {
    SelfTestVerdict {
        gpu_index,
        usable: false,
        diagnostic: Some(diagnostic_to_proto(found)),
    }
}

/// The worker's verdicts from this launch: one per GPU of its list that had none yet, the first one written. A verdict
/// for a GPU the launch wasn't given, or a second one for a GPU, is ignored with a warning.
fn launch_verdicts(job_id: &str, log: &SelfTestLog, job: &SelfTestJob) -> Vec<SelfTestVerdict> {
    let mut taken: Vec<SelfTestVerdict> = Vec::new();
    for verdict in &log.verdicts {
        let gpu_index = verdict.gpu_index;
        if job.decided_gpu_indices.contains(&gpu_index) {
            continue;
        }
        let listed = job.launch_gpu_indices.contains(&gpu_index);
        let repeated = taken.iter().any(|kept| kept.gpu_index == gpu_index);
        if !listed || repeated {
            let index = gpu_index.to_string();
            log_warn(
                "a self-test verdict for a GPU the launch wasn't given, or a second one, was ignored",
                &[("job_id", job_id), ("gpu_index", &index)],
            );
            continue;
        }
        taken.push(clean_worker_verdict(verdict));
    }
    if log.undecodable_records > 0 {
        log_warn(
            "self-test records that don't decode were ignored",
            &[("job_id", job_id)],
        );
    }
    taken
}

/// Under the job lock: forgets the launch's worker link, process and kill cause, and notes the GPUs that have a
/// verdict now. Returns the job as it stands.
fn clear_launch(state: &NodeState, job_id: &str, verdicts: &[SelfTestVerdict]) -> Option<SelfTestJob> {
    let mut table = lock_jobs(state);
    let record = find_record_mut(&mut table, job_id)?;
    record.worker = None;
    record.process = None;
    record.node_kill = None;
    record.info.pid = 0;
    record.info.process_group_id = 0;
    let job = record.self_test.as_mut()?;
    for verdict in verdicts {
        if !job.decided_gpu_indices.contains(&verdict.gpu_index) {
            job.decided_gpu_indices.push(verdict.gpu_index);
        }
    }
    Some(job.clone())
}

/// The job's final outcome, or None when the next launch starts (contracts 4.4, "The job's final state"). The
/// node's kill cause is read from `facts`, taken before it was cleared.
pub fn launch_end(facts: &LaunchFacts, job: &SelfTestJob, log: &SelfTestLog, gained: bool) -> Option<JobOutcome> {
    if job.cancel_requested {
        if facts.outcome.state == JobState::Cancelled {
            return Some(facts.outcome.clone());
        }
        return Some(cancelled_outcome());
    }
    let final_run_state = run_state_is_final(facts.last_run_state);
    if log.completed || final_run_state || facts.exited_ok || !gained {
        return Some(facts.outcome.clone());
    }
    None
}
/// A launch whose run log ends with a final run state of the job (`completed`, `failed`, `cancelled`) ends the job
/// with it: the worker refuses any launch after one (contracts 4.4; part B's `check_launch`).
fn run_state_is_final(state: Option<State>) -> bool {
    let Some(State::RunState(value)) = state else {
        return false;
    };
    FINAL_RUN_STATES.iter().any(|final_state| *final_state as i32 == value)
}

/// The first list's GPUs still without a verdict, in order; empty means one last launch that writes `completed`.
fn remaining_gpus(job: &SelfTestJob) -> Vec<u32> {
    job.first_gpu_indices
        .iter()
        .copied()
        .filter(|gpu_index| !job.decided_gpu_indices.contains(gpu_index))
        .collect()
}

fn cancelled_outcome() -> JobOutcome {
    JobOutcome {
        state: JobState::Cancelled,
        reason: String::new(),
        diagnostic: None,
    }
}

/// One `job.progress` on `WatchLive` when the node starts the next launch (contracts 4.4, "The node's verdicts").
fn publish_relaunch_progress(
    state: &NodeState,
    job_id: &str,
    job: &SelfTestJob,
    blamed: Option<&SelfTestVerdict>,
    remaining: &[u32],
) {
    let total = job.first_gpu_indices.len().max(1);
    let decided = job.decided_gpu_indices.len().min(total);
    let progress = JobProgress {
        fraction: decided as f32 / total as f32,
        message: relaunch_message(blamed, remaining),
    };
    let event = LiveEvent {
        job_id: job_id.to_string(),
        emitted_unix_ms: now_unix_ms(),
        payload: Some(LivePayload::JobProgress(progress)),
        ..LiveEvent::default()
    };
    publish_live_event(&state.live, event);
}

/// `GPU 1 timed out (RRS-H1003); starting the next launch for GPUs 2, 3`, and the like.
pub fn relaunch_message(blamed: Option<&SelfTestVerdict>, remaining: &[u32]) -> String {
    let what = match blamed {
        Some(verdict) => {
            let code = verdict
                .diagnostic
                .as_ref()
                .map(|found| found.code.as_str())
                .unwrap_or_default();
            let happened = if code == CODE_GPU_TIMED_OUT {
                "timed out"
            } else {
                "crashed the worker"
            };
            format!("GPU {} {happened} ({code})", verdict.gpu_index)
        }
        None => "the self-test stopped with no GPU in progress".to_string(),
    };
    if remaining.is_empty() {
        return format!("{what}; starting the last launch, which records the end");
    }
    let listed: Vec<String> = remaining.iter().map(u32::to_string).collect();
    format!("{what}; starting the next launch for GPUs {}", listed.join(", "))
}

// ---- Applying the verdicts ----

/// Merges the verdicts into the live profile, then writes `hardware_profile.json` (contracts 4.4, "Applying the
/// verdicts"). A job with no started record yet changes nothing; one whose environment isn't the node's current pick
/// is stale and changes nothing either. One writer at a time: the profile's lock is held across the write.
fn apply_self_test_verdicts(
    state: &NodeState,
    job_id: &str,
    job: &SelfTestJob,
    log: &SelfTestLog,
    verdicts: Vec<SelfTestVerdict>,
) {
    let Some(started) = &log.started else {
        return;
    };
    let current = current_pick(state).map(|(pick, _)| pick);
    if !made_in_current_pick(&job.environment_id, started, current.as_ref()) {
        log_warn(
            "a self-test's verdicts are stale and weren't applied",
            &[("job_id", job_id)],
        );
        return;
    }
    let run_id = job_info(state, job_id).map(|info| info.run_id).unwrap_or_default();
    let section = SelfTestSection {
        job_id: job_id.to_string(),
        run_id,
        environment_id: job.environment_id.clone(),
        environment_lock_hash: job.environment_lock_hash.clone(),
        gpu_indices: started.gpu_indices.clone(),
        fingerprint: started
            .fingerprint
            .as_ref()
            .map_or(serde_json::Value::Null, hardware_fingerprint_to_json),
    };
    // One writer of the file at a time, in the order of the merges; the profile's own lock is held only for the
    // merge, so GetHardware and admissions never wait on the disk. The caller records the job's final state only after
    // this returns, so the file is still written before the end.
    let _one_writer = state.profile_file_lock.lock().unwrap_or_else(PoisonError::into_inner);
    let profile = {
        let mut hardware = state.hardware.lock().unwrap_or_else(PoisonError::into_inner);
        merge_verdicts(&mut hardware, verdicts);
        hardware.self_test_unix_ms = now_unix_ms();
        hardware.clone()
    };
    let path = hardware_profile_path(&state.paths);
    if let Err(reason) = write_hardware_profile_file(&path, &profile, &section) {
        log_warn(
            "hardware_profile.json couldn't be written",
            &[("job_id", job_id), ("reason", &reason)],
        );
    }
    log_unusable_gpus(&profile);
}

/// Verdicts are applied only when the run's started record names the environment of the node's current pick: the
/// job's environment id (`job.json`) and the fingerprint's lock hash (contracts 4.4).
pub fn made_in_current_pick(environment_id: &str, started: &SelfTestStarted, current: Option<&CurrentPick>) -> bool {
    let Some(current) = current else {
        return false;
    };
    let lock_hash = started
        .fingerprint
        .as_ref()
        .map(|fingerprint| fingerprint.environment_hash.as_str())
        .unwrap_or_default();
    environment_id == current.environment_id && lock_hash == current.lock_hash
}

/// A worker's verdict as the node keeps it: its text is untrusted (the job wrote it), so only a self-test code is
/// taken (else the verdict is `RRS-H1002`, unusable), `usable` follows the code, the catalog gives the severity and
/// the fix, and the message is cut to one line of `VERDICT_MESSAGE_MAX_CHARACTERS` printable characters.
pub fn clean_worker_verdict(verdict: &SelfTestVerdict) -> SelfTestVerdict {
    let gpu_index = verdict.gpu_index;
    let Some(found) = &verdict.diagnostic else {
        return SelfTestVerdict {
            gpu_index,
            usable: verdict.usable,
            diagnostic: None,
        };
    };
    if !WORKER_VERDICT_CODES.contains(&found.code.as_str()) {
        let index = gpu_index.to_string();
        let refused = diagnostic(
            CODE_GPU_CRASHED,
            &[("gpu_index", &index), ("kernel", UNREADABLE_VERDICT_KERNEL)],
        );
        return unusable_verdict(gpu_index, &refused);
    }
    let mut cleaned = diagnostic_to_proto(&diagnostic(&found.code, &[]));
    cleaned.message = clean_text(&found.message, VERDICT_MESSAGE_MAX_CHARACTERS);
    SelfTestVerdict {
        gpu_index,
        usable: found.code == CODE_GPU_CAPTURE_FAILED,
        diagnostic: Some(cleaned),
    }
}

/// One line of printable text: control characters and the bidirectional overrides removed, cut to `max_characters`.
pub fn clean_text(text: &str, max_characters: usize) -> String {
    let kept = text
        .chars()
        .filter(|character| !character.is_control() && !BIDI_OVERRIDES.contains(character));
    kept.take(max_characters).collect()
}
/// A job a restarted node reattached, whose process is gone: the log's verdicts are applied before the job is
/// finalized; the GPU in progress is blamed only when this node's watchdog killed it (a node can't tell a hang from
/// its own death).
pub fn apply_vanished_self_test(state: &NodeState, job_id: &str, node_kill: Option<NodeKill>) {
    let Some(job) = self_test_of(state, job_id) else {
        return;
    };
    let log = read_job_log(state, job_id);
    let mut verdicts = launch_verdicts(job_id, &log, &job);
    let in_progress = gpu_in_progress(&log, &job.launch_gpu_indices, &job.decided_gpu_indices);
    if let (Some(gpu_index), Some(NodeKill::SelfTestWatchdog { .. })) = (in_progress, node_kill) {
        let index = gpu_index.to_string();
        let seconds = state.job_options.self_test.gpu_timeout.as_secs().to_string();
        let timed_out = diagnostic(
            CODE_GPU_TIMED_OUT,
            &[("gpu_index", &index), ("budget_seconds", &seconds)],
        );
        verdicts.push(unusable_verdict(gpu_index, &timed_out));
    }
    apply_self_test_verdicts(state, job_id, &job, &log, verdicts);
}
/// The self-test part of a reattached `doctor_selftest` record: the GPUs and environment its `job.json` names (the
/// current launch's), so its verdicts can be applied and the watchdog can follow it.
pub fn reattached_self_test_job(
    spec: &JobSpec,
    environment_id: &str,
    environment_lock_hash: &str,
    started: Option<&SelfTestStarted>,
) -> SelfTestJob {
    let launch_gpu_indices = spec
        .resources
        .as_ref()
        .map(|resources| resources.gpu_indices.clone())
        .unwrap_or_default();
    // A follow-up launch's list is the first list's GPUs without a verdict, so the rest were decided before it.
    let first_gpu_indices = match started {
        Some(started) => started.gpu_indices.clone(),
        None => launch_gpu_indices.clone(),
    };
    let decided_gpu_indices = first_gpu_indices
        .iter()
        .copied()
        .filter(|gpu_index| !launch_gpu_indices.contains(gpu_index))
        .collect();
    SelfTestJob {
        first_gpu_indices,
        launch_gpu_indices,
        environment_id: environment_id.to_string(),
        environment_lock_hash: environment_lock_hash.to_string(),
        decided_gpu_indices,
        ..SelfTestJob::default()
    }
}
/// A reattached `doctor_selftest` job: its self-test part is entered from `job.json`, and, when its launch still runs,
/// the watchdog follows it with its clocks started again from the reattach (contracts 4.4).
pub fn reattach_self_test(
    state: &Arc<NodeState>,
    spec: &JobSpec,
    job_file: &JobFile,
    process: Option<ProcessIdentity>,
) {
    let log = read_self_test_log(&run_events_log_path(&state.paths, &spec.run_id), &spec.job_id);
    let environment_id = &job_file.environment_id;
    let lock_hash = &job_file.environment_lock_hash;
    let mut job = reattached_self_test_job(spec, environment_id, lock_hash, log.started.as_ref());
    job.started_unix_ms = job_file.started_unix_ms;
    // A next launch runs in the pick's folder, and only while the pick is still the one the job started in.
    if let Some((pick, folder)) = current_pick(state)
        && pick.environment_id == *environment_id
        && pick.lock_hash == *lock_hash
    {
        job.environment_folder = folder;
    }
    {
        let mut table = lock_jobs(state);
        if let Some(record) = find_record_mut(&mut table, &spec.job_id) {
            record.self_test = Some(job);
        }
    }
    if let Some(identity) = process {
        tokio::spawn(follow_reattached_launch(
            Arc::clone(state),
            spec.job_id.clone(),
            identity,
        ));
    }
}
// ---- Signals ----

/// How this kind takes a signal (see the top). A `CANCEL`, `KILL` or `TERMINATE` is noted under the job lock, so a
/// launch that ends meanwhile starts no next one.
pub fn self_test_signal(state: &NodeState, job_id: &str, signal: JobSignal) -> SelfTestSignal {
    let mut table = lock_jobs(state);
    let Some(record) = find_record_mut(&mut table, job_id) else {
        return SelfTestSignal::NotSelfTest;
    };
    if record.info.kind() != JobKind::DoctorSelftest {
        return SelfTestSignal::NotSelfTest;
    }
    if !matches!(signal, JobSignal::Cancel | JobSignal::Kill | JobSignal::Terminate) {
        return SelfTestSignal::Refused("a doctor_selftest job takes only CANCEL, TERMINATE and KILL");
    }
    if rastai_core::states::is_terminal_job_state(record.info.state()) {
        return SelfTestSignal::Deliver;
    }
    // A process that has exited is no launch either: the launch's end is being decided (its link and process are
    // cleared a moment later), and a cancel then must still stop the next launch.
    let process_gone = record
        .process
        .as_ref()
        .is_none_or(|process| !is_running_process(process));
    let between_launches = process_gone && is_between_launches(record);
    let Some(job) = record.self_test.as_mut() else {
        return SelfTestSignal::Deliver;
    };
    job.cancel_requested = true;
    if between_launches {
        return SelfTestSignal::TakenBetweenLaunches;
    }
    SelfTestSignal::Deliver
}

/// A job past its first spawn with no process now: a launch ended and the next isn't spawned yet.
fn is_between_launches(record: &JobRecord) -> bool {
    record.info.state() == JobState::Running || record.info.state() == JobState::Stopping
}

/// A signal noted as a cancel that then wasn't delivered: the launches go on.
pub fn forget_self_test_cancel(state: &NodeState, job_id: &str) {
    let mut table = lock_jobs(state);
    if let Some(job) = find_record_mut(&mut table, job_id).and_then(|record| record.self_test.as_mut()) {
        job.cancel_requested = false;
    }
}

// ---- Small helpers ----

fn self_test_of(state: &NodeState, job_id: &str) -> Option<SelfTestJob> {
    let table = lock_jobs(state);
    find_record(&table, job_id).and_then(|record| record.self_test.clone())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::jobs::exit_cause::{RunLogFacts, StderrTail};

    fn log_with(begun: &[u32], verdicts: &[u32]) -> SelfTestLog {
        SelfTestLog {
            begun: begun.to_vec(),
            verdicts: verdicts
                .iter()
                .map(|gpu_index| SelfTestVerdict {
                    gpu_index: *gpu_index,
                    usable: true,
                    diagnostic: None,
                })
                .collect(),
            ..SelfTestLog::default()
        }
    }

    // The GPU in progress is the last begun one of this launch's list without a verdict; none between two GPUs, and
    // an earlier launch's GPU the node already decided never is.
    #[test]
    fn the_gpu_in_progress_is_the_last_begun_one_without_a_verdict() {
        assert_eq!(gpu_in_progress(&log_with(&[0], &[]), &[0, 1], &[]), Some(0));
        assert_eq!(gpu_in_progress(&log_with(&[0], &[0]), &[0, 1], &[]), None);
        assert_eq!(gpu_in_progress(&log_with(&[0, 1], &[0]), &[0, 1], &[]), Some(1));
        assert_eq!(gpu_in_progress(&log_with(&[0], &[]), &[1], &[0]), None);
        assert_eq!(gpu_in_progress(&log_with(&[5], &[]), &[0, 1], &[]), None);
    }

    #[test]
    fn a_spec_with_a_field_the_daemon_leaves_empty_names_it() {
        let empty = JobSpec::default();
        assert_eq!(filled_spec_field(&empty), None);
        let with_empty_resources = JobSpec {
            resources: Some(ResourceRequest::default()),
            ..JobSpec::default()
        };
        assert_eq!(filled_spec_field(&with_empty_resources), None);
        let cases = [
            (
                JobSpec {
                    environment_id: "cpu".to_string(),
                    ..JobSpec::default()
                },
                "environment_id",
            ),
            (
                JobSpec {
                    arguments_json: "{}".to_string(),
                    ..JobSpec::default()
                },
                "arguments_json",
            ),
            (
                JobSpec {
                    data_policy: "local-only".to_string(),
                    ..JobSpec::default()
                },
                "data_policy",
            ),
            (
                JobSpec {
                    network_hosts: vec!["h".to_string()],
                    ..JobSpec::default()
                },
                "network_hosts",
            ),
            (
                JobSpec {
                    resources: Some(ResourceRequest {
                        gpu_indices: vec![0],
                        ..ResourceRequest::default()
                    }),
                    ..JobSpec::default()
                },
                "resources",
            ),
        ];
        for (spec, field) in cases {
            assert_eq!(filled_spec_field(&spec), Some(field));
        }
    }

    fn facts(exit: ProcessExit, node_kill: Option<NodeKill>, completed: bool) -> LaunchFacts {
        facts_of_exit(&ExitFacts {
            job_id: "job_a".to_string(),
            exit,
            registered: true,
            node_kill,
            oom_kill_rose: false,
            start_refusal: None,
            run_log: RunLogFacts {
                completed,
                ..RunLogFacts::default()
            },
            stderr: StderrTail::default(),
            event_log_path: String::new(),
            free_bytes: None,
        })
    }

    fn job(cancel_requested: bool) -> SelfTestJob {
        SelfTestJob {
            first_gpu_indices: vec![0, 1],
            launch_gpu_indices: vec![0, 1],
            cancel_requested,
            ..SelfTestJob::default()
        }
    }

    const WATCHDOG: NodeKill = NodeKill::SelfTestWatchdog {
        start_timeout_seconds: 120,
    };

    // A launch that gained a verdict and was killed or crashed goes on; one that gained none ends the job (RRS-J1003
    // for the watchdog's kill); `completed` ends it; a cancel always ends it `cancelled`.
    #[test]
    fn a_launch_goes_on_only_after_progress_and_never_after_a_cancel() {
        let log = SelfTestLog::default();
        let killed = facts(ProcessExit::Signal(9), Some(WATCHDOG), false);
        assert_eq!(launch_end(&killed, &job(false), &log, true), None);
        let crashed = facts(ProcessExit::Signal(11), None, false);
        assert_eq!(launch_end(&crashed, &job(false), &log, true), None);
        let no_progress = launch_end(&killed, &job(false), &log, false).unwrap();
        assert_eq!(no_progress.state, JobState::Failed);
        let found = no_progress.diagnostic.unwrap();
        assert_eq!(found.code, "RRS-J1003");
        assert!(found.message.contains("made no progress in 120 s"), "{}", found.message);
        let completed_log = SelfTestLog {
            completed: true,
            ..SelfTestLog::default()
        };
        let finished = facts(ProcessExit::Code(0), None, true);
        assert_eq!(
            launch_end(&finished, &job(false), &completed_log, true).unwrap().state,
            JobState::Succeeded
        );
        let cancelled = launch_end(&killed, &job(true), &log, true).unwrap();
        assert_eq!(cancelled.state, JobState::Cancelled);
        let mut failed_run = facts(ProcessExit::Code(1), None, false);
        failed_run.last_run_state = Some(State::RunState(RunState::Failed as i32));
        let ended = launch_end(&failed_run, &job(false), &log, true).unwrap();
        assert_eq!(
            ended.state,
            JobState::Failed,
            "a final run state is never followed by a launch"
        );
    }

    #[test]
    fn only_records_of_the_launchs_gpus_restart_the_watchdogs_clock() {
        let log = log_with(&[0, 5, 1], &[0, 5]);
        assert_eq!(listed_progress(&log, &[0, 1]), 3);
        assert_eq!(listed_progress(&log, &[1]), 1);
    }

    // A verdict for a GPU the launch wasn't given, a second one for a GPU, and one for a GPU an earlier launch
    // decided are ignored: one verdict per GPU, the first the launch wrote (contracts 4.4, "The node's watchdog").
    #[test]
    fn only_the_first_verdict_of_a_listed_gpu_is_taken() {
        let verdict = |gpu_index: u32, usable: bool| SelfTestVerdict {
            gpu_index,
            usable,
            diagnostic: None,
        };
        let log = SelfTestLog {
            verdicts: vec![verdict(1, true), verdict(1, false), verdict(7, true), verdict(0, false)],
            ..SelfTestLog::default()
        };
        let mut launch = job(false);
        launch.launch_gpu_indices = vec![1, 2];
        launch.decided_gpu_indices = vec![0];
        assert_eq!(launch_verdicts("job_a", &log, &launch), vec![verdict(1, true)]);
        // What it takes is cleaned: a foreign code becomes the node's own RRS-H1002, unusable.
        let foreign = SelfTestLog {
            verdicts: vec![SelfTestVerdict {
                gpu_index: 1,
                usable: true,
                diagnostic: Some(rastai_proto::common::v1::Diagnostic {
                    code: "RRS-S0006".to_string(),
                    ..Default::default()
                }),
            }],
            ..SelfTestLog::default()
        };
        let taken = launch_verdicts("job_a", &foreign, &launch);
        assert!(!taken[0].usable);
        assert_eq!(taken[0].diagnostic.as_ref().unwrap().code, CODE_GPU_CRASHED);
    }

    #[test]
    fn the_remaining_gpus_keep_the_first_lists_order() {
        let mut decided = job(false);
        decided.decided_gpu_indices = vec![0];
        assert_eq!(remaining_gpus(&decided), vec![1]);
        decided.decided_gpu_indices = vec![1, 0];
        assert!(remaining_gpus(&decided).is_empty());
    }

    #[test]
    fn the_relaunch_message_names_what_happened_and_what_is_next() {
        let timed_out = SelfTestVerdict {
            gpu_index: 1,
            usable: false,
            diagnostic: Some(diagnostic_to_proto(&diagnostic(CODE_GPU_TIMED_OUT, &[]))),
        };
        assert_eq!(
            relaunch_message(Some(&timed_out), &[2, 3]),
            "GPU 1 timed out (RRS-H1003); starting the next launch for GPUs 2, 3"
        );
        let crashed = SelfTestVerdict {
            diagnostic: Some(diagnostic_to_proto(&diagnostic(CODE_GPU_CRASHED, &[]))),
            ..timed_out
        };
        assert!(relaunch_message(Some(&crashed), &[2]).starts_with("GPU 1 crashed the worker (RRS-H1002)"));
        assert!(relaunch_message(None, &[]).starts_with("the self-test stopped with no GPU in progress"));
    }
    // No GPU is blamed for a launch that ends after a cancel, whatever its exit (contracts 4.4: "a cancel taken
    // first ends the job cancelled"); without a cancel the same crash blames the GPU in progress, and the watchdog's
    // kill gives RRS-H1003 with the GPU clock as its budget.
    #[test]
    fn a_cancelled_launch_blames_no_gpu_and_the_watchdog_blames_the_one_in_progress() {
        let crashed = facts(ProcessExit::Signal(11), None, false);
        assert!(node_verdict(&crashed, Some(0), true, 60).is_none());
        let failed_exit = facts(ProcessExit::Code(1), None, false);
        assert!(node_verdict(&failed_exit, Some(0), true, 60).is_none());
        let blamed = node_verdict(&crashed, Some(0), false, 60).unwrap();
        assert_eq!(blamed.diagnostic.unwrap().code, CODE_GPU_CRASHED);
        assert!(
            node_verdict(&crashed, None, false, 60).is_none(),
            "no GPU in progress, no blame"
        );
        let killed = facts(ProcessExit::Signal(9), Some(WATCHDOG), false);
        let timed_out = node_verdict(&killed, Some(1), false, 60).unwrap().diagnostic.unwrap();
        assert_eq!(timed_out.code, CODE_GPU_TIMED_OUT);
        assert!(timed_out.message.contains("60 seconds"), "{}", timed_out.message);
    }

    // A cancel taken before the watchdog fires turns the watchdog's kill into the cancel's own KILL (4.4).
    #[test]
    fn a_cancel_taken_first_makes_the_watchdogs_kill_the_cancels() {
        assert_eq!(watchdog_kill_cause(true, 120), NodeKill::KillSignal);
        assert_eq!(watchdog_kill_cause(false, 120), WATCHDOG);
    }

    // A worker's verdict keeps only a self-test code, takes `usable` from it, and its message is cut to one clean line.
    #[test]
    fn a_worker_verdict_is_cleaned_before_it_is_kept() {
        let worker_verdict = |code: &str, usable: bool, message: &str| SelfTestVerdict {
            gpu_index: 2,
            usable,
            diagnostic: Some(rastai_proto::common::v1::Diagnostic {
                code: code.to_string(),
                message: message.to_string(),
                fix_command_id: "something.else".to_string(),
                ..Default::default()
            }),
        };
        let long = format!("wrong\u{202E}math\n{}", "x".repeat(2000));
        let kept = clean_worker_verdict(&worker_verdict("RRS-H1001", true, &long));
        assert!(!kept.usable, "an RRS-H1001 GPU is never usable");
        let found = kept.diagnostic.unwrap();
        assert_eq!(found.code, "RRS-H1001");
        assert_eq!(found.message.chars().count(), VERDICT_MESSAGE_MAX_CHARACTERS);
        assert!(found.message.starts_with("wrongmath"), "{}", found.message);
        // Control characters go too (#368): an escape or a newline would let a worker draw or split what is shown.
        let controlled = clean_worker_verdict(&worker_verdict("RRS-H1001", false, "a\u{1b}[2Jb\nc\rd\te"));
        let message = controlled.diagnostic.unwrap().message;
        assert!(!message.chars().any(char::is_control), "{message:?}");
        assert_eq!(message, "a[2Jbcde");
        assert_ne!(found.fix_command_id, "something.else", "the fix is the catalog's");
        let warning = clean_worker_verdict(&worker_verdict("RRS-H1004", false, "capture"));
        assert!(warning.usable);
        let foreign = clean_worker_verdict(&worker_verdict("RRS-S0006", true, "anything"));
        assert!(!foreign.usable);
        assert_eq!(foreign.diagnostic.unwrap().code, CODE_GPU_CRASHED);
        let clean_pass = SelfTestVerdict {
            gpu_index: 2,
            usable: true,
            diagnostic: None,
        };
        assert_eq!(clean_worker_verdict(&clean_pass), clean_pass);
    }

    fn started_with_lock(lock_hash: &str) -> SelfTestStarted {
        SelfTestStarted {
            gpu_indices: vec![0],
            fingerprint: Some(rastai_proto::common::v1::HardwareFingerprint {
                environment_hash: lock_hash.to_string(),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn verdicts_count_only_when_made_in_the_current_pick() {
        let pick = CurrentPick {
            environment_id: "cuda13".to_string(),
            lock_hash: "blake3:aa".to_string(),
        };
        assert!(made_in_current_pick(
            "cuda13",
            &started_with_lock("blake3:aa"),
            Some(&pick)
        ));
        assert!(!made_in_current_pick(
            "cuda13",
            &started_with_lock("blake3:bb"),
            Some(&pick)
        ));
        assert!(!made_in_current_pick(
            "cpu",
            &started_with_lock("blake3:aa"),
            Some(&pick)
        ));
        assert!(!made_in_current_pick("cuda13", &started_with_lock("blake3:aa"), None));
    }

    // A reattached follow-up launch: the first list comes from the started record, and the GPUs not in the current
    // launch's list were decided before it, so they are never tested again.
    #[test]
    fn a_reattached_follow_up_knows_which_gpus_were_decided() {
        let spec = JobSpec {
            resources: Some(ResourceRequest {
                gpu_indices: vec![2],
                ..ResourceRequest::default()
            }),
            ..JobSpec::default()
        };
        let started = SelfTestStarted {
            gpu_indices: vec![0, 1, 2],
            fingerprint: None,
        };
        let job = reattached_self_test_job(&spec, "cuda13", "", Some(&started));
        assert_eq!(job.first_gpu_indices, vec![0, 1, 2]);
        assert_eq!(job.launch_gpu_indices, vec![2]);
        assert_eq!(job.decided_gpu_indices, vec![0, 1]);
    }

    /// A node whose `cpu` environment is a developer-named folder, so its pick is (`cpu`, no lock hash).
    fn state_with_named_cpu_environment(name: &str) -> (std::path::PathBuf, NodeState) {
        use rastai_core::paths::DataPaths;
        use rastai_core::settings::{default_settings, node_settings, resolve_settings};
        use rastai_proto::common::v1::HardwareProfile;

        use crate::hardware::system_hardware_sources;
        use crate::identity::load_or_create_identity;
        use crate::jobs::supervisor::{JobEnvironment, default_job_options};
        use crate::node::{NodeMode, NodeOptions, build_node_state};

        let folder = std::env::temp_dir().join(format!("rastai-self-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let environment = JobEnvironment {
            environment_id: "cpu".to_string(),
            folder: folder.join("cpu-dev"),
        };
        let options = NodeOptions {
            mode: NodeMode::Embedded,
            paths: DataPaths {
                config: folder.join("config"),
                data: folder.join("data"),
                cache: folder.join("cache"),
                state: folder.join("state"),
                runtime: folder.join("run"),
            },
            settings: node_settings(&resolve_settings(&[default_settings()])),
            hardware_sources: system_hardware_sources(),
            jobs: default_job_options(vec![environment]),
        };
        let identity = load_or_create_identity(&folder.join("node.key")).unwrap();
        (folder, build_node_state(options, identity, HardwareProfile::default()))
    }

    // At apply time the started record must name the current pick: a self-test made under another lock changes
    // neither the live profile nor hardware_profile.json (contracts 4.4).
    #[test]
    fn verdicts_made_in_another_environment_are_not_applied() {
        let (folder, state) = state_with_named_cpu_environment("apply");
        let job = SelfTestJob {
            environment_id: "cpu".to_string(),
            ..SelfTestJob::default()
        };
        let stale_log = SelfTestLog {
            started: Some(started_with_lock("blake3:another-lock")),
            ..SelfTestLog::default()
        };
        apply_self_test_verdicts(&state, "job_a", &job, &stale_log, Vec::new());
        assert_eq!(current_hardware(&state).self_test_unix_ms, 0);
        assert!(!hardware_profile_path(&state.paths).exists());
        let current_log = SelfTestLog {
            started: Some(started_with_lock("")),
            ..SelfTestLog::default()
        };
        apply_self_test_verdicts(&state, "job_a", &job, &current_log, Vec::new());
        assert!(current_hardware(&state).self_test_unix_ms > 0);
        assert!(hardware_profile_path(&state.paths).exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    // A cancel that lands after the launch's process exited, before its link and process are cleared, is taken as a
    // cancel between launches, never refused with RRS-J0004 (the next launch must not start).
    #[test]
    fn a_cancel_after_the_process_exited_is_taken_between_launches() {
        let (folder, state) = state_with_named_cpu_environment("exited");
        let spec = JobSpec {
            job_id: "job_a".to_string(),
            run_id: "run_a".to_string(),
            kind: JobKind::DoctorSelftest as i32,
            ..JobSpec::default()
        };
        let mut record = crate::jobs::supervisor::new_record(&state, &spec);
        record.info.state = JobState::Running as i32;
        record.process = Some(ProcessIdentity {
            pid: u32::MAX - 1,
            process_group_id: u32::MAX - 1,
            start_ticks: 1,
            boot_id: "gone".to_string(),
        });
        record.self_test = Some(SelfTestJob::default());
        lock_jobs(&state).records.push(record);
        assert!(matches!(
            self_test_signal(&state, "job_a", JobSignal::Cancel),
            SelfTestSignal::TakenBetweenLaunches
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
