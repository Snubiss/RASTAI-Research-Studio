//! The node-native `download` job (contracts 4.4, "The node-native download job"; layout rust-node-gateway-proto.md
//! 7.9; platform flow 1.5): `downloads.rs`'s `download_model` run as a job of the supervisor, inside the node, with
//! no worker process.
//!
//! - **Arguments.** `JobSpec.arguments_json` is a `ModelDownloadArgs`. The node fetches repository files only: a file
//!   entry with a `url`, or `headers_only`, is `RRS-N0004` until the task that builds them lands.
//! - **Token.** `DaemonTokenSource` asks the daemon's `GetSecret` for `hf_download` before the first request to the
//!   Hub, and again when the value it holds expires within `HF_TOKEN_RENEW_MARGIN_SECONDS`. An answer is final: an
//!   empty value or a code on it (`RRS-S4005`, `RRS-S4006`, `RRS-S4007`, kept as the outcome's note) means no token
//!   for the rest of the job, and a value that comes with a code is discarded. A call that fails is no answer: a held
//!   token that hasn't expired is still used, and the job asks again at most every `HF_TOKEN_RETRY_SECONDS`. Without
//!   a token a public repository still downloads and a gated one fails with `RRS-N3005`. The value lives only in the
//!   source's memory, dropped when the transfer ends: never in job.json, a log, an event or an error.
//! - **Live.** Progress goes to the job's live queue as `download.progress`; each egress report of a request becomes an
//!   `egress.active` event of the job.
//! - **The end.** The job's `JobInfo.download_finished` holds the `download.finished` payload once it has ended; the
//!   daemon writes the record from it (contracts 7.3).
//! - **Signals.** `CANCEL` and `KILL` end the job `cancelled`, `TERMINATE` the same with reason `preempted`, from the
//!   moment the job is listed until its outcome is fixed: `DownloadStop` is made with the job's record, the transfer
//!   waits on it, and the model hash reads it between chunks and is abandoned. The `.incomplete` file stays for a
//!   later job to resume.
//! - **The commit.** With the plan's `commit` in the arguments (M2-19) the listing is asked at that commit and a
//!   listing of another one is `RRS-N3016`; the ref of `revision` is still written last.
//! - **After a node restart** the transfer is gone with the node: reattach.rs ends the job `failed` with
//!   `RRS-J3007`, and a new job with the same arguments resumes from the partial files. A job that had ended keeps its
//!   `last_error` and `download_finished` in its final job.json, and a restarted node lists it with them (M2-19).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rastai_core::paths::{hf_cache_dir, read_path_environment, run_dir};
use rastai_core::proto_json::job_spec_to_json;
use rastai_core::settings::NodeSettings;
use rastai_core::states::job_state_name;
use rastai_core::time::now_unix_ms;
use rastai_core::wire::{diagnostic_from_proto, diagnostic_to_proto};
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::{log_diagnostic, log_warn};
use rastai_formats::byte_source::{ByteSource, FileSource};
use rastai_formats::commands::model::ModelDownloadArgs;
use rastai_formats::commands::parse_arguments;
use rastai_formats::error::FormatsError;
use rastai_formats::hashing::model_hash;
use rastai_proto::common::v1::{Diagnostic as ProtoDiagnostic, JobState};
use rastai_proto::events::v1::{DownloadFinished, EgressActive};
use rastai_proto::node::v1::{GetSecretRequest, GetSecretResponse, JobInfo, JobSignal, JobSpec, LiveEvent, live_event};
use rastai_transport::http_client::{EgressReport, EgressTag, HttpTarget};
use tokio::sync::{Notify, mpsc};

use crate::downloads::{
    DownloadOptions, DownloadOutcome, DownloadRequest, HF_DOWNLOAD_EGRESS_PURPOSE, HF_LOCK_POLL_SECONDS,
    HF_LOCK_WAIT_SECONDS, HfTokenFuture, HfTokenSource, LiveDownloadObserver, RetryPolicy, WAITING_FOR_LOCK_CODE,
    download_model, offline_from_environment, production_hub, production_retry_policy,
};
use crate::error::{NodeError, node_error_diagnostic};
use crate::hf_cache;
use crate::hub_client::get_secret;
use crate::jobs::exit_cause::{JobOutcome, PREEMPTED_REASON};
use crate::jobs::job_file::{JobFile, write_job_file};
use crate::jobs::supervisor::{
    close_download_stop, download_stop_of, finish_download_job, job_info_of, job_may_ask_for_secret,
    record_download_start, record_job_file, set_job_state,
};
use crate::live::{close_live_subject, publish_live_event};
use crate::node::NodeState;
use crate::permissions::HF_DOWNLOAD_PURPOSE;

/// How early the job asks the daemon for a new token: when the one it holds expires within this time (contracts 4.4,
/// "within a minute"). The daemon hands out a value for 900 seconds (contracts 8.5).
pub const HF_TOKEN_RENEW_MARGIN_SECONDS: u64 = 60;
/// How long the job waits before it asks again after a `GetSecret` call that failed or timed out (contracts 4.4): a
/// daemon that is restarting or busy is not asked before every file.
pub const HF_TOKEN_RETRY_SECONDS: u64 = 30;
/// The command whose arguments a download job carries (contracts 4.4).
const MODEL_DOWNLOAD_COMMAND_ID: &str = "model.download";
/// The weight files the model hash is made over (contracts 8.6).
const SAFETENSORS_SUFFIX: &str = ".safetensors";
/// How many egress reports wait for the live queue. A report is small, and a full channel drops one: the badge
/// refreshes again within the transport's report interval.
const EGRESS_CHANNEL_CAPACITY: usize = 64;
const CODE_JOB_NOT_STARTED: &str = "RRS-J0001";
const CODE_BAD_ARGUMENTS: &str = "RRS-J2001";
const CODE_LACKS_CAPABILITY: &str = "RRS-N0004";
/// A download a restarted node ended: it ran inside the node and stopped with it (contracts 9.1).
const CODE_LOST_WITH_NODE: &str = "RRS-J3007";
/// Why a weight file's read failed once the job was asked to stop; the hash is abandoned, so nobody reads it.
const STOPPED_READ_REASON: &str = "the download job was asked to stop";
/// A downloaded weight file the model hash couldn't open (contracts 10.3).
const CODE_UNREADABLE_DATA: &str = "RRS-S0006";
const DOWNLOAD_KIND_NAME: &str = "download";

/// Where a download job reaches the Hub and how it waits: `production_download_job_options` in the product, the fake
/// Hub and shorter waits in tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadJobOptions {
    pub hub: HttpTarget,
    pub retry: RetryPolicy,
    pub lock_wait: Duration,
    pub lock_poll: Duration,
    /// How early a held token is renewed (`HF_TOKEN_RENEW_MARGIN_SECONDS`).
    pub token_renew_margin: Duration,
    /// How long after a failed `GetSecret` call the job asks again (`HF_TOKEN_RETRY_SECONDS`).
    pub token_retry_interval: Duration,
}

/// The product's download job: the real Hub, 10 tries from 1 s doubling to 60 s, a 10 minute lock wait.
pub fn production_download_job_options() -> DownloadJobOptions {
    DownloadJobOptions {
        hub: production_hub(),
        retry: production_retry_policy(),
        lock_wait: Duration::from_secs(HF_LOCK_WAIT_SECONDS),
        lock_poll: Duration::from_secs(HF_LOCK_POLL_SECONDS),
        token_renew_margin: Duration::from_secs(HF_TOKEN_RENEW_MARGIN_SECONDS),
        token_retry_interval: Duration::from_secs(HF_TOKEN_RETRY_SECONDS),
    }
}

/// A download job's stop request: the first `CANCEL`, `TERMINATE` or `KILL`. The supervisor makes it with the job's
/// record, so a signal is honoured from the moment the job is listed; the transfer waits on it, and the model hash
/// reads it before every chunk.
#[derive(Debug, Default)]
pub struct DownloadStop {
    signal: Mutex<Option<JobSignal>>,
    /// The same fact as `signal.is_some()`, read without a lock before every chunk the hash reads.
    requested: AtomicBool,
    wake: Notify,
}

impl DownloadStop {
    /// Asks the job to stop. False when a stop was already asked for: the first signal decides.
    pub(crate) fn request(&self, signal: JobSignal) -> bool {
        let mut held = self.signal.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_some() {
            return false;
        }
        *held = Some(signal);
        self.requested.store(true, Ordering::SeqCst);
        // notify_one keeps a permit when nobody waits yet, so a request made before the transfer starts isn't lost.
        self.wake.notify_one();
        true
    }

    /// The signal asked for, if any.
    pub(crate) fn requested_signal(&self) -> Option<JobSignal> {
        *self.signal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }
}

/// Starts an admitted download job: checks its arguments, writes its job.json, and runs the transfer on a task of its
/// own. A refusal ends the job `failed` with its code, as the supervisor's other refusals do.
pub(crate) async fn launch_download_job(state: &Arc<NodeState>, spec: JobSpec) -> JobInfo {
    let job_id = spec.job_id.clone();
    set_job_state(state, &job_id, JobState::Starting, "", None);
    let request = match download_request(&spec, &state.node_id) {
        Ok(request) => request,
        Err(refusal) => return end_before_start(state, &job_id, refusal),
    };
    let job_file = download_job_file(state, &spec);
    if let Err(reason) = write_download_job_file(&job_file) {
        let refusal = diagnostic(CODE_JOB_NOT_STARTED, &[("job_id", &job_id), ("reason", &reason)]);
        return end_before_start(state, &job_id, refusal);
    }
    let started_unix_ms = job_file.started_unix_ms;
    record_job_file(state, &job_id, job_file);
    record_download_start(state, &job_id, started_unix_ms);
    let stop = download_stop_of(state, &job_id).unwrap_or_default();
    // A signal that came while the job was queued or starting ends it here, before any request to the Hub.
    if let Some(signal) = stop.requested_signal() {
        let (outcome, finished) = stopped_outcome(signal, &request);
        finish_download_job(state, &job_id, outcome, Some(finished));
        return job_info_of(state, &job_id).unwrap_or_default();
    }
    set_job_state(state, &job_id, JobState::Running, "", None);
    tokio::spawn(run_download(Arc::clone(state), job_id.clone(), request, stop));
    job_info_of(state, &job_id).unwrap_or_default()
}

/// The job's end after a node restart (reattach.rs): the transfer died with the node (contracts 9.1).
pub(crate) fn lost_with_node_outcome(job_id: &str) -> JobOutcome {
    JobOutcome {
        state: JobState::Failed,
        reason: String::new(),
        diagnostic: Some(diagnostic(CODE_LOST_WITH_NODE, &[("job_id", job_id)])),
    }
}

/// The request `arguments_json` names, or the refusal: text that isn't a `ModelDownloadArgs` (`RRS-J2001`), or a
/// part the node can't fetch yet (`RRS-N0004`).
// A refusal is one diagnostic, the job's own `last_error`; it is the rare path.
#[allow(clippy::result_large_err)]
fn download_request(spec: &JobSpec, node_id: &str) -> Result<DownloadRequest, Diagnostic> {
    let arguments: ModelDownloadArgs = parse_arguments(MODEL_DOWNLOAD_COMMAND_ID, &spec.arguments_json)
        .map_err(|problems| bad_arguments(&spec.job_id, &problems))?;
    let lacks = |capability: &str| {
        diagnostic(
            CODE_LACKS_CAPABILITY,
            &[("node_id", node_id), ("capability", capability)],
        )
    };
    if arguments.headers_only {
        return Err(lacks("headers-only download"));
    }
    if arguments.files.iter().any(|file| !file.url.is_empty()) {
        return Err(lacks("download of a file by url"));
    }
    Ok(DownloadRequest {
        model_ref: arguments.model_ref,
        revision: arguments.revision,
        commit: arguments.commit,
        only_files: arguments.files.into_iter().map(|file| file.name).collect(),
    })
}

fn bad_arguments(job_id: &str, problems: &[Diagnostic]) -> Diagnostic {
    let first = problems.first().map_or("", |problem| problem.message.as_str());
    let reason = format!("its arguments aren't model.download arguments: {first}");
    diagnostic(CODE_BAD_ARGUMENTS, &[("job_id", job_id), ("reason", &reason)])
}

fn end_before_start(state: &NodeState, job_id: &str, refusal: Diagnostic) -> JobInfo {
    let outcome = JobOutcome {
        state: JobState::Failed,
        reason: String::new(),
        diagnostic: Some(refusal),
    };
    finish_download_job(state, job_id, outcome, None);
    job_info_of(state, job_id).unwrap_or_default()
}

/// The job's `job.json`: its ids, kind, state and spec. A download has no process, token or environment, and its
/// spec holds no secret (contracts 4.4).
fn download_job_file(state: &NodeState, spec: &JobSpec) -> JobFile {
    let run_folder = run_dir(&state.paths, &spec.run_id);
    JobFile {
        job_id: spec.job_id.clone(),
        run_id: spec.run_id.clone(),
        kind: DOWNLOAD_KIND_NAME.to_string(),
        state: job_state_name(JobState::Running).to_string(),
        started_unix_ms: now_unix_ms(),
        job_spec: job_spec_to_json(spec),
        run_folder: run_folder.to_string_lossy().into_owned(),
        ..JobFile::default()
    }
}

/// Writes the job.json, making its folder first: a download has no run.json, so nothing made the folder before
/// (contracts 4.4).
fn write_download_job_file(job_file: &JobFile) -> Result<(), String> {
    let run_folder = Path::new(&job_file.run_folder);
    std::fs::create_dir_all(run_folder).map_err(|error| format!("{} can't be made: {error}", run_folder.display()))?;
    write_job_file(run_folder, job_file)
}

// ---- The transfer ----

/// How the transfer ended: on its own, or stopped by a signal.
enum TransferEnd {
    Finished(Result<DownloadOutcome, NodeError>),
    Stopped(JobSignal),
}

/// Runs the transfer until it ends or a signal stops it, then ends the job with its outcome and `download_finished`.
async fn run_download(state: Arc<NodeState>, job_id: String, request: DownloadRequest, stop: Arc<DownloadStop>) {
    let (egress_tag, egress_reports) = job_egress_tag(&job_id);
    let forwarder = tokio::spawn(forward_egress_reports(
        Arc::clone(&state),
        job_id.clone(),
        egress_reports,
    ));
    let options = download_options(&state, egress_tag);
    let tokens = DaemonTokenSource::new(&state, &job_id);
    let observer = LiveDownloadObserver::new(Arc::clone(&state.live), &job_id);
    let end = tokio::select! {
        result = download_model(&request, &options, &observer, &tokens) => TransferEnd::Finished(result),
        signal = wait_for_stop(&stop) => TransferEnd::Stopped(signal),
    };
    // The token is dropped as soon as the transfer no longer needs it, before the hash.
    let secret_note = tokens.note().await;
    drop(tokens);
    // Dropping the options drops the last sender of egress reports, so the forwarder ends after the queued ones.
    let cache_root = options.cache_root.clone();
    drop(options);
    let _ = forwarder.await;
    let settled = settle_transfer(end, &request, &cache_root, secret_note, &stop).await;
    // From here a signal is refused as too late; one accepted before this point ends the job cancelled.
    let (outcome, finished) = match close_download_stop(&state, &job_id) {
        Some(signal) => stopped_outcome(signal, &request),
        None => settled,
    };
    let ending_state = Arc::clone(&state);
    let ending_job_id = job_id.clone();
    // The terminal job.json is written with an fsync: blocking file work, off the runtime's threads.
    let ended = tokio::task::spawn_blocking(move || {
        finish_download_job(&ending_state, &ending_job_id, outcome, Some(finished));
    })
    .await;
    if let Err(error) = ended {
        log_warn(
            "ending a download job failed",
            &[("job_id", &job_id), ("reason", &error.to_string())],
        );
    }
    close_live_subject(&state.live, &job_id);
}

/// The first signal asked for, whenever it comes.
async fn wait_for_stop(stop: &DownloadStop) -> JobSignal {
    loop {
        // The future is made before the check, so a request between the check and the wait still wakes it.
        let woken = stop.wake.notified();
        if let Some(signal) = stop.requested_signal() {
            return signal;
        }
        woken.await;
    }
}

/// The job's options from the node's settings: the cache folder, offline mode and the free-space margin.
fn download_options(state: &NodeState, egress: EgressTag) -> DownloadOptions {
    let settings = current_settings(state);
    let job_options = &state.job_options.downloads;
    DownloadOptions {
        hub: job_options.hub.clone(),
        egress: Some(egress),
        cache_root: hub_cache_root(&settings),
        offline: offline_from_environment(settings.hf_offline),
        free_space_margin_bytes: settings.free_space_margin_bytes,
        lock_wait: job_options.lock_wait,
        lock_poll: job_options.lock_poll,
        retry: job_options.retry.clone(),
    }
}

/// `hf.cache_dir`, else the Hugging Face tools' own cache (contracts 8.1). The home folder can't be unknown on a
/// running node; if it is, the cache sits under the current folder, where the download then fails visibly.
pub fn hub_cache_root(settings: &NodeSettings) -> PathBuf {
    if let Some(folder) = &settings.hf_cache_dir_override {
        return folder.clone();
    }
    match read_path_environment() {
        Ok(environment) => hf_cache_dir(&environment),
        Err(_) => PathBuf::from("."),
    }
}

fn current_settings(state: &NodeState) -> NodeSettings {
    state
        .settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// The job's egress tag: purpose `hf_download`, the job as its subject. The downloader gives a CDN request its own
/// purpose, `hf_cdn_download` (contracts 7.3).
fn job_egress_tag(job_id: &str) -> (EgressTag, mpsc::Receiver<EgressReport>) {
    let (sender, receiver) = mpsc::channel(EGRESS_CHANNEL_CAPACITY);
    let tag = EgressTag {
        purpose: HF_DOWNLOAD_EGRESS_PURPOSE.to_string(),
        subject_id: job_id.to_string(),
        reports: sender,
    };
    (tag, receiver)
}

/// Puts each egress report on the job's live queue as `egress.active`, until every sender is gone.
async fn forward_egress_reports(state: Arc<NodeState>, job_id: String, mut reports: mpsc::Receiver<EgressReport>) {
    while let Some(report) = reports.recv().await {
        publish_live_event(&state.live, egress_live_event(&job_id, report));
    }
}

fn egress_live_event(job_id: &str, report: EgressReport) -> LiveEvent {
    let active = EgressActive {
        purpose: report.purpose,
        host: report.host,
        subject_id: report.subject_id,
    };
    LiveEvent {
        job_id: job_id.to_string(),
        session_id: String::new(),
        emitted_unix_ms: now_unix_ms(),
        payload: Some(live_event::Payload::EgressActive(active)),
    }
}

/// The job's outcome and its `download.finished` payload (contracts 4.4).
async fn settle_transfer(
    end: TransferEnd,
    request: &DownloadRequest,
    cache_root: &Path,
    secret_note: Option<ProtoDiagnostic>,
    stop: &Arc<DownloadStop>,
) -> (JobOutcome, DownloadFinished) {
    match end {
        TransferEnd::Finished(Ok(outcome)) => {
            let (hash, hash_problem) = hash_downloaded_model(cache_root, &outcome, stop).await;
            let note = success_note(hash_problem, &outcome, secret_note);
            let finished = DownloadFinished {
                model_ref: request.model_ref.clone(),
                revision: outcome.commit.clone(),
                ok: true,
                model_hash: hash,
                size_bytes: outcome.bytes_total,
                diagnostic: note,
                license: outcome.license.clone(),
                gated: outcome.gated,
                fetched_every_file: outcome.fetched_every_file,
            };
            (ended_as(JobState::Succeeded, "", None), finished)
        }
        TransferEnd::Finished(Err(error)) => {
            let reason = node_error_diagnostic(&error);
            let finished = unfinished_download(request, Some(diagnostic_to_proto(&reason)));
            (ended_as(JobState::Failed, "", Some(reason)), finished)
        }
        TransferEnd::Stopped(signal) => stopped_outcome(signal, request),
    }
}

/// A job a signal stopped: `cancelled`, with reason `preempted` for `TERMINATE` (contracts 4.4).
fn stopped_outcome(signal: JobSignal, request: &DownloadRequest) -> (JobOutcome, DownloadFinished) {
    let reason = if signal == JobSignal::Terminate {
        PREEMPTED_REASON
    } else {
        ""
    };
    (
        ended_as(JobState::Cancelled, reason, None),
        unfinished_download(request, None),
    )
}

fn ended_as(state: JobState, reason: &str, diagnostic: Option<Diagnostic>) -> JobOutcome {
    JobOutcome {
        state,
        reason: reason.to_string(),
        diagnostic,
    }
}

/// A download that didn't finish names the revision it was asked for: it may not have reached the listing.
fn unfinished_download(request: &DownloadRequest, reason: Option<ProtoDiagnostic>) -> DownloadFinished {
    DownloadFinished {
        model_ref: request.model_ref.clone(),
        revision: request.revision.clone(),
        ok: false,
        model_hash: String::new(),
        size_bytes: 0,
        diagnostic: reason,
        license: String::new(),
        gated: false,
        fetched_every_file: false,
    }
}

/// The note on a success, in the order of contracts 4.4: the model hash's problem, the lock wait, the secret's code.
fn success_note(
    hash_problem: Option<Diagnostic>,
    outcome: &DownloadOutcome,
    secret_note: Option<ProtoDiagnostic>,
) -> Option<ProtoDiagnostic> {
    if let Some(problem) = hash_problem {
        return Some(diagnostic_to_proto(&problem));
    }
    if let Some(file_name) = outcome.waited_files.first() {
        let waited = diagnostic(WAITING_FOR_LOCK_CODE, &[("file_name", file_name)]);
        return Some(diagnostic_to_proto(&waited));
    }
    secret_note
}

/// The model hash over the download's `.safetensors` files (contracts 8.6), read from the snapshot: empty with no such
/// file, and empty with the reader's diagnostic when one can't be read. A stop asked for while it reads makes the
/// next read fail, and the caller then discards the result.
async fn hash_downloaded_model(
    cache_root: &Path,
    outcome: &DownloadOutcome,
    stop: &Arc<DownloadStop>,
) -> (String, Option<Diagnostic>) {
    let repo_dir = hf_cache::repo_dir(cache_root, &outcome.model_ref);
    let weight_files: Vec<PathBuf> = outcome
        .files
        .iter()
        .filter(|name| name.ends_with(SAFETENSORS_SUFFIX))
        .map(|name| hf_cache::snapshot_path(&repo_dir, &outcome.commit, name))
        .collect();
    if weight_files.is_empty() {
        return (String::new(), None);
    }
    let stop = Arc::clone(stop);
    // Hashing reads every tensor byte: blocking work, off the runtime's threads.
    let hashed = tokio::task::spawn_blocking(move || hash_or_problem(&weight_files, &stop)).await;
    hash_task_result(hashed)
}

/// The hash task's result. A task that panicked or was cancelled made no hash: the note says so (`RRS-S0006`), so
/// a success never carries an empty hash without a reason.
fn hash_task_result(
    hashed: Result<(String, Option<Diagnostic>), tokio::task::JoinError>,
) -> (String, Option<Diagnostic>) {
    match hashed {
        Ok(hash_and_problem) => hash_and_problem,
        Err(error) => {
            let reason = format!("the model hash couldn't be made: {error}");
            (
                String::new(),
                Some(diagnostic(CODE_UNREADABLE_DATA, &[("reason", &reason)])),
            )
        }
    }
}

/// The hash, or an empty one with the problem that stopped it.
fn hash_or_problem(paths: &[PathBuf], stop: &DownloadStop) -> (String, Option<Diagnostic>) {
    match hash_weight_files(paths, stop) {
        Ok(hash) => (hash, None),
        Err(problem) => (String::new(), Some(problem)),
    }
}

// A refusal is the safetensors reader's own diagnostic, kept whole as the note.
#[allow(clippy::result_large_err)]
fn hash_weight_files(paths: &[PathBuf], stop: &DownloadStop) -> Result<String, Diagnostic> {
    let mut sources = Vec::new();
    for path in paths {
        if stop.is_requested() {
            return Err(unreadable_weights(path, STOPPED_READ_REASON));
        }
        let file = File::open(path).map_err(|error| unreadable_weights(path, &error.to_string()))?;
        sources.push(StoppableSource {
            source: FileSource { file },
            stop,
        });
    }
    let borrowed: Vec<&dyn ByteSource> = sources.iter().map(|source| source as &dyn ByteSource).collect();
    model_hash(&borrowed)
}

/// A weight file whose every read first checks the job's stop: the hash of a large model reads for minutes.
struct StoppableSource<'a> {
    source: FileSource,
    stop: &'a DownloadStop,
}

impl ByteSource for StoppableSource<'_> {
    fn length(&self) -> u64 {
        self.source.length()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<(), FormatsError> {
        if self.stop.is_requested() {
            return Err(FormatsError::ReadFailed {
                offset,
                length: buffer.len() as u64,
                reason: STOPPED_READ_REASON.to_string(),
            });
        }
        self.source.read_at(offset, buffer)
    }
}

fn unreadable_weights(path: &Path, reason: &str) -> Diagnostic {
    let reason = format!("{}: {reason}", path.display());
    diagnostic(CODE_UNREADABLE_DATA, &[("reason", &reason)])
}

// ---- The token ----

/// The `hf_download` token of one job, asked of the daemon's `GetSecret` (see the top). No Debug: it holds the value.
pub(crate) struct DaemonTokenSource {
    state: Arc<NodeState>,
    job_id: String,
    renew_margin_ms: i64,
    retry_interval_ms: i64,
    held: tokio::sync::Mutex<HeldToken>,
}

/// What the source holds. `done` is set once the daemon answered without a value: the job then goes on without a
/// token and asks no more. `next_ask_unix_ms` holds off a new ask after a call that got no answer.
#[derive(Default)]
struct HeldToken {
    value: String,
    expires_unix_ms: i64,
    done: bool,
    next_ask_unix_ms: i64,
    note: Option<ProtoDiagnostic>,
}

impl DaemonTokenSource {
    pub(crate) fn new(state: &Arc<NodeState>, job_id: &str) -> DaemonTokenSource {
        let job_options = &state.job_options.downloads;
        DaemonTokenSource {
            state: Arc::clone(state),
            job_id: job_id.to_string(),
            renew_margin_ms: milliseconds(job_options.token_renew_margin),
            retry_interval_ms: milliseconds(job_options.token_retry_interval),
            held: tokio::sync::Mutex::new(HeldToken::default()),
        }
    }

    /// The first code an answer carried, for the outcome's note.
    pub(crate) async fn note(&self) -> Option<ProtoDiagnostic> {
        self.held.lock().await.note.clone()
    }

    async fn current_token(&self) -> Option<String> {
        let mut held = self.held.lock().await;
        if held.done {
            return None;
        }
        let now = now_unix_ms();
        if !held.value.is_empty() && now.saturating_add(self.renew_margin_ms) < held.expires_unix_ms {
            return Some(held.value.clone());
        }
        if now >= held.next_ask_unix_ms {
            self.ask_daemon(&mut held, now).await;
        }
        unexpired_value(&mut held, now_unix_ms())
    }

    /// One `GetSecret`. The response is taken apart at once and never formatted: its Debug prints the value.
    async fn ask_daemon(&self, held: &mut HeldToken, now: i64) {
        if !job_may_ask_for_secret(&self.state, &self.job_id, HF_DOWNLOAD_PURPOSE) {
            give_up(held);
            return;
        }
        let request = GetSecretRequest {
            purpose: HF_DOWNLOAD_PURPOSE.to_string(),
            job_id: self.job_id.clone(),
        };
        let GetSecretResponse {
            value,
            expires_unix_ms,
            diagnostic,
        } = match get_secret(&self.state, request).await {
            Ok(response) => response,
            Err(reason) => {
                log_warn(
                    "the Hub token couldn't be asked for; the download goes on with what it holds",
                    &[("job_id", &self.job_id), ("reason", &reason)],
                );
                held.next_ask_unix_ms = now.saturating_add(self.retry_interval_ms);
                return;
            }
        };
        if let Some(code) = diagnostic {
            // An answer with a code is no token, even if a value came with it (contracts 4.4).
            drop(value);
            log_diagnostic(&diagnostic_from_proto(&code), &[("job_id", &self.job_id)]);
            held.note.get_or_insert(code);
            give_up(held);
            return;
        }
        if value.is_empty() {
            give_up(held);
            return;
        }
        held.value = value;
        held.expires_unix_ms = expires_unix_ms;
    }
}

/// The daemon answered without a token: none for the rest of the job, and the old value is dropped now.
fn give_up(held: &mut HeldToken) {
    held.done = true;
    held.value.clear();
}

/// The held value while it hasn't expired; an expired one is dropped.
fn unexpired_value(held: &mut HeldToken, now: i64) -> Option<String> {
    if held.value.is_empty() || now >= held.expires_unix_ms {
        held.value.clear();
        return None;
    }
    Some(held.value.clone())
}

fn milliseconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

impl HfTokenSource for DaemonTokenSource {
    fn hf_token(&self) -> HfTokenFuture<'_> {
        Box::pin(self.current_token())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rastai_core::ids::{IdPrefix, new_id};
    use rastai_proto::node::v1::JobKind;

    fn spec_with(arguments_json: &str) -> JobSpec {
        JobSpec {
            job_id: new_id(IdPrefix::Job).unwrap(),
            run_id: new_id(IdPrefix::Run).unwrap(),
            kind: JobKind::Download as i32,
            arguments_json: arguments_json.to_string(),
            ..JobSpec::default()
        }
    }

    #[test]
    fn the_arguments_are_model_download_arguments_by_file_name() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let text = format!(
            r#"{{"model_ref":"acme/tiny","revision":"v1","commit":"{commit}","files":[{{"name":"a.safetensors"}}]}}"#
        );
        let spec = spec_with(&text);
        let request = download_request(&spec, "node_x").unwrap();
        assert_eq!(request.model_ref, "acme/tiny");
        assert_eq!(request.revision, "v1");
        assert_eq!(request.commit, commit);
        assert_eq!(request.only_files, vec!["a.safetensors".to_string()]);
    }

    #[test]
    fn text_that_isnt_model_download_arguments_is_j2001() {
        for text in ["", "[]", r#"{"revision":"main"}"#, r#"{"model_ref":7}"#] {
            let refusal = download_request(&spec_with(text), "node_x").unwrap_err();
            assert_eq!(refusal.code, CODE_BAD_ARGUMENTS, "{text}");
        }
    }

    #[test]
    fn url_files_and_headers_only_are_not_built_yet() {
        let by_url =
            r#"{"model_ref":"acme/tiny","files":[{"name":"labels.json","url":"https://x/y","hash":"blake3:00"}]}"#;
        let headers = r#"{"model_ref":"acme/tiny","headers_only":true}"#;
        for text in [by_url, headers] {
            let refusal = download_request(&spec_with(text), "node_x").unwrap_err();
            assert_eq!(refusal.code, CODE_LACKS_CAPABILITY, "{text}");
        }
    }

    // The egress tag names the job and the Hub's purpose, and each report becomes the job's egress.active event.
    #[test]
    fn an_egress_report_becomes_the_jobs_egress_event() {
        let (tag, _reports) = job_egress_tag("job_1");
        assert_eq!(tag.purpose, "hf_download");
        assert_eq!(tag.subject_id, "job_1");
        let report = EgressReport {
            purpose: "hf_cdn_download".to_string(),
            host: "cdn.example".to_string(),
            subject_id: "job_1".to_string(),
        };
        let event = egress_live_event("job_1", report);
        assert_eq!(event.job_id, "job_1");
        let Some(live_event::Payload::EgressActive(active)) = event.payload else {
            panic!("not an egress event");
        };
        assert_eq!(active.purpose, "hf_cdn_download");
        assert_eq!(active.host, "cdn.example");
    }

    // CANCEL and KILL end the job cancelled; TERMINATE the same with reason preempted. Neither says why in
    // download.finished, and the requested revision stands: the commit may not be known.
    #[tokio::test]
    async fn a_stopped_transfer_is_cancelled_and_terminate_is_preempted() {
        let request = DownloadRequest {
            model_ref: "acme/tiny".to_string(),
            revision: "main".to_string(),
            commit: String::new(),
            only_files: Vec::new(),
        };
        for (signal, reason) in [
            (JobSignal::Cancel, ""),
            (JobSignal::Kill, ""),
            (JobSignal::Terminate, PREEMPTED_REASON),
        ] {
            let end = TransferEnd::Stopped(signal);
            let stop = Arc::new(DownloadStop::default());
            let (outcome, finished) = settle_transfer(end, &request, Path::new("."), None, &stop).await;
            assert_eq!(outcome.state, JobState::Cancelled);
            assert_eq!(outcome.reason, reason);
            assert_eq!(outcome.diagnostic, None);
            assert!(!finished.ok);
            assert_eq!(finished.revision, "main");
            assert_eq!(finished.diagnostic, None);
        }
    }

    // The first signal decides; a later one is refused, and a request made before anyone waits isn't lost.
    #[tokio::test]
    async fn the_first_stop_request_decides_and_wakes_a_later_wait() {
        let stop = DownloadStop::default();
        assert!(stop.request(JobSignal::Terminate));
        assert!(!stop.request(JobSignal::Kill));
        assert_eq!(wait_for_stop(&stop).await, JobSignal::Terminate);
    }

    /// A valid safetensors file with one float32 tensor of `element_count` elements.
    fn tiny_safetensors(element_count: usize) -> Vec<u8> {
        let mut header = format!(
            r#"{{"weight":{{"dtype":"F32","shape":[{element_count}],"data_offsets":[0,{}]}}}}"#,
            element_count * 4
        );
        while header.len() % 8 != 0 {
            header.push(' ');
        }
        let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend(std::iter::repeat_n(7_u8, element_count * 4));
        bytes
    }

    // The hash checks the stop before every file and every read: asked to stop, it makes no hash.
    #[test]
    fn a_stop_abandons_the_model_hash() {
        let folder = std::env::temp_dir().join(format!("rndj-hash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("model.safetensors");
        std::fs::write(&path, tiny_safetensors(1024)).unwrap();
        let paths = vec![path];

        let running = DownloadStop::default();
        let (hash, problem) = hash_or_problem(&paths, &running);
        assert!(hash.starts_with("blake3:"), "{hash}");
        assert_eq!(problem, None);

        let stopped = DownloadStop::default();
        stopped.request(JobSignal::Cancel);
        let (hash, problem) = hash_or_problem(&paths, &stopped);
        assert!(hash.is_empty());
        assert!(problem.is_some());
        // Past the check before each file, a read is refused too.
        let file = File::open(&paths[0]).unwrap();
        let source = StoppableSource {
            source: FileSource { file },
            stop: &stopped,
        };
        assert!(source.read_at(0, &mut [0_u8; 8]).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    // A hash task that panicked made no hash: the success carries the reason as its note, never a silent empty hash.
    #[tokio::test]
    async fn a_hash_task_that_panicked_is_the_s0006_note() {
        let panicked = tokio::task::spawn_blocking(|| -> (String, Option<Diagnostic>) { panic!("a reader bug") }).await;
        let (hash, note) = hash_task_result(panicked);
        assert!(hash.is_empty());
        assert_eq!(note.unwrap().code, CODE_UNREADABLE_DATA);
    }

    // A held value is used until it expires, and dropped after.
    #[test]
    fn a_held_token_is_used_until_it_expires() {
        let mut held = HeldToken {
            value: "hf_held".to_string(),
            expires_unix_ms: 1_000,
            ..HeldToken::default()
        };
        assert_eq!(unexpired_value(&mut held, 999), Some("hf_held".to_string()));
        assert_eq!(unexpired_value(&mut held, 1_000), None);
        assert!(held.value.is_empty());
    }

    #[test]
    fn the_success_note_prefers_the_hash_then_the_lock_then_the_secret() {
        let secret = Some(diagnostic_to_proto(&diagnostic(
            "RRS-S4006",
            &[("path", "secrets.enc"), ("reason", "damaged")],
        )));
        let mut outcome = DownloadOutcome::default();
        assert_eq!(success_note(None, &outcome, secret.clone()), secret);
        outcome.waited_files.push("model.safetensors".to_string());
        assert_eq!(
            success_note(None, &outcome, secret.clone()).unwrap().code,
            WAITING_FOR_LOCK_CODE
        );
        let problem = unreadable_weights(Path::new("x"), "gone");
        assert_eq!(success_note(Some(problem), &outcome, secret).unwrap().code, "RRS-S0006");
    }
}
