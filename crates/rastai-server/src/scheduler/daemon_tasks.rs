//! `daemon_task` jobs, the daemon's own (contracts 4.4, "`daemon_task` jobs are the daemon's own" and
//! "`EnsureEnvironment` from the daemon"; 9.1). M2-19 has one: `system.env.install`'s, which holds a node's
//! `EnsureEnvironment` stream.
//!
//! - **The row.** The command writes the job's `jobs` row with kind `daemon_task`, `run_id` empty and `node_id` the
//!   node it acts on, `starting`. The task records `starting → running` once the node opened the stream, then its end
//!   from `running`: `succeeded` on the `EnvironmentInfo` with `ready` true, `failed` with the last progress's
//!   `Diagnostic`, or `failed` with `RRS-N2002` for a stream that ended without either. Only the task (and
//!   `job.cancel`, below) moves the row: the scheduler's queue, `reconcile_node` and `mark_running_jobs_lost` skip
//!   the kind (nodes/reconcile.rs `jobs_on_node`), so no `node_id` makes them take it.
//! - **Its own loop.** Handlers get a `&Server`, so a command hands the task to `run_daemon_tasks`, the loop
//!   daemon.rs starts beside the scheduler, which runs each on a task of its own.
//! - **A ready plan ends at once** (6.6): when the plan says the environment is ready, the row goes `starting →
//!   running → succeeded` with no `EnsureEnvironment` call and no sync, also when it is ready only through a
//!   developer-named folder (review round 1 of #361, question 3).
//! - **One install per environment.** A second `system.env.install` of the same node and environment while one is
//!   live answers the live job instead of starting another, as `model.download` answers a live download.
//! - **Progress** is each `EnvironmentProgress` as an ephemeral `job.progress` about the job: its fraction, and its
//!   state and message as one line (7.3).
//! - **Cancel.** `job.cancel` records the row `cancelled` (if it is still live) and drops the task's stream, which
//!   stops the node's uv (4.4); the next ensure deletes the folder without a marker. A task whose row is already final
//!   when it would record a move records nothing and stops.
//! - **A daemon that stops** takes the task's stream with it. At the next start, after the store opens and before the
//!   scheduler's first pass, `fail_leftover_daemon_tasks` records every live `daemon_task` row `failed` with
//!   `RRS-J3005`; such a job is never resubmitted.
//! - **Its end wakes the scheduler**, which launches the jobs held for their environment (`RRS-H2006`,
//!   environment_holds.rs).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::states::{is_terminal_job_state, job_state_name, parse_job_state};
use rastai_core::time::now_unix_ms;
use rastai_core::wire::diagnostic_from_proto;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_warn;
use rastai_proto::common::v1::{EventClass, JobState};
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{BusEvent, EventPayload, JobProgress};
use rastai_proto::node::v1::ensure_environment_event::Payload as EnsurePayload;
use rastai_proto::node::v1::{EnsureEnvironmentEvent, EnsureEnvironmentRequest, EnvironmentProgress};
use rastai_store::index::reads::open_index_reader;
use rastai_store::index::runs::{JobFilter, JobRow, list_jobs};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;
use tokio::sync::{mpsc, oneshot};

use crate::commands::context::{core_failure, store_failure};
use crate::events::bus::publish;
use crate::events::daemon_events::DAEMON_SOURCE;
use crate::nodes::node_links::ensure_environment_on_node;
use crate::nodes::reconcile::{read_job, record_daemon_task_move};
use crate::scheduler::queue::wake_scheduler;
use crate::server_state::Server;
use crate::shutdown::wait_until_stopping;

/// `jobs.kind` of a daemon task (contracts 9.1).
pub const DAEMON_TASK_KIND: &str = "daemon_task";
const JOB_PROGRESS_EVENT: &str = "job.progress";
/// A daemon task whose stream died with the daemon (contracts 9.1).
const CODE_LOST_WITH_DAEMON: &str = "RRS-J3005";
/// A stream that ended without the environment's info or a failure (contracts 4.4).
const CODE_STREAM_ENDED: &str = "RRS-N2002";

/// An install the command asked for, on its way to `run_daemon_tasks`.
pub struct DaemonTaskStart {
    pub job_id: String,
    pub node_id: String,
    pub request: EnsureEnvironmentRequest,
    /// Fires when `job.cancel` cancels the job.
    cancelled: oneshot::Receiver<()>,
}

/// A live install of this daemon: what it installs, and how `job.cancel` stops it.
pub struct LiveInstall {
    pub node_id: String,
    pub environment_id: String,
    cancel: oneshot::Sender<()>,
}

/// The daemon tasks of this daemon: the channel to their loop, and the live installs by job id.
pub struct DaemonTasks {
    starts: mpsc::UnboundedSender<DaemonTaskStart>,
    /// Taken once by `run_daemon_tasks`.
    waiting_starts: Mutex<Option<mpsc::UnboundedReceiver<DaemonTaskStart>>>,
    /// How many installs were handed to the loop since the daemon started: a ready plan's never is (6.6), which a
    /// test reads without racing the node (`installs_handed_to_loop`).
    handed_to_loop: AtomicU64,
    /// A tokio lock: `reserve_install` holds it across the new job's row write, so an id it answers always has a row.
    installs: tokio::sync::Mutex<HashMap<String, LiveInstall>>,
}

pub fn new_daemon_tasks() -> DaemonTasks {
    let (starts, waiting_starts) = mpsc::unbounded_channel();
    DaemonTasks {
        starts,
        waiting_starts: Mutex::new(Some(waiting_starts)),
        handed_to_loop: AtomicU64::new(0),
        installs: tokio::sync::Mutex::new(HashMap::new()),
    }
}

/// How an install ended: the row's final state and its diagnostic. None when the row was already final (cancelled).
type TaskEnd = Option<(JobState, Option<Diagnostic>)>;

/// `system.env.install`'s job: answers a live install of the same node and environment, else writes a new job's
/// `starting` row and either ends it `succeeded` at once (`ready`, the plan's) or hands the install to
/// `run_daemon_tasks`. Returns the job's id.
pub async fn start_environment_install(
    server: &Server,
    node_id: &str,
    request: EnsureEnvironmentRequest,
    ready: bool,
) -> Result<String, Vec<Diagnostic>> {
    let (cancel, cancelled) = oneshot::channel();
    let job_id = match reserve_install(server, node_id, &request.environment_id, cancel).await? {
        Reservation::Live(job_id) => return Ok(job_id),
        Reservation::New(job_id) => job_id,
    };
    if ready {
        end_ready_install(server, &job_id).await;
        return Ok(job_id);
    }
    let start = DaemonTaskStart {
        job_id: job_id.clone(),
        node_id: node_id.to_string(),
        request,
        cancelled,
    };
    let daemon_tasks = &server.scheduler.daemon_tasks;
    if daemon_tasks.starts.send(start).is_err() {
        // The loop is gone only while the daemon stops; the row is swept at the next start (RRS-J3005).
        log_warn(
            "a daemon task couldn't start: the daemon is stopping",
            &[("job_id", &job_id)],
        );
    }
    daemon_tasks.handed_to_loop.fetch_add(1, Ordering::Relaxed);
    Ok(job_id)
}

/// How many installs this daemon has handed to its loop, each one that may call `EnsureEnvironment`.
pub fn installs_handed_to_loop(server: &Server) -> u64 {
    server.scheduler.daemon_tasks.handed_to_loop.load(Ordering::Relaxed)
}

/// What `reserve_install` found: a live install of the same environment, or the id of a new one, now live with its
/// `starting` row written.
enum Reservation {
    Live(String),
    New(String),
}

/// Under one hold of the live installs: the live install of this node and environment, else a new job whose
/// `starting` row is written before it is entered as live and the hold ends. So two commands at once never start two
/// installs, and a job id answered as live always has its row (`job.get` never says `RRS-J0005` for it).
async fn reserve_install(
    server: &Server,
    node_id: &str,
    environment_id: &str,
    cancel: oneshot::Sender<()>,
) -> Result<Reservation, Vec<Diagnostic>> {
    let mut installs = server.scheduler.daemon_tasks.installs.lock().await;
    if let Some(job_id) = live_install_of(&installs, node_id, environment_id) {
        return Ok(Reservation::Live(job_id));
    }
    let job_id = new_id(IdPrefix::Job).map_err(|error| core_failure(&error))?;
    let row = starting_row(&job_id, node_id);
    write_index(&server.store.index, IndexWrite::UpsertJob(row))
        .await
        .map_err(|error| store_failure(&error))?;
    let install = LiveInstall {
        node_id: node_id.to_string(),
        environment_id: environment_id.to_string(),
        cancel,
    };
    installs.insert(job_id.clone(), install);
    Ok(Reservation::New(job_id))
}

/// The live install of exactly this node and environment, if any: another environment on the same node, or the same
/// environment on another node, is a different install.
fn live_install_of(installs: &HashMap<String, LiveInstall>, node_id: &str, environment_id: &str) -> Option<String> {
    installs
        .iter()
        .find(|(_, install)| install.node_id == node_id && install.environment_id == environment_id)
        .map(|(job_id, _)| job_id.clone())
}

/// A plan already `ready` (6.6): `starting → running → succeeded` (the existing 9.1 moves), no stream, no sync.
async fn end_ready_install(server: &Server, job_id: &str) {
    if record_daemon_task_move(server, job_id, JobState::Running, None).await {
        record_daemon_task_move(server, job_id, JobState::Succeeded, None).await;
    }
    forget_install(server, job_id).await;
    wake_scheduler(server);
}

/// The `starting` row of a new daemon task.
fn starting_row(job_id: &str, node_id: &str) -> JobRow {
    JobRow {
        job_id: job_id.to_string(),
        run_id: String::new(),
        node_id: node_id.to_string(),
        kind: DAEMON_TASK_KIND.to_string(),
        state: job_state_name(JobState::Starting).to_string(),
        pid: None,
        process_group_id: None,
        exit_code: None,
        error_code: String::new(),
    }
}

/// Runs each daemon task a command hands over, on a task of its own, until the daemon stops.
pub async fn run_daemon_tasks(server: Arc<Server>) {
    let taken = server
        .scheduler
        .daemon_tasks
        .waiting_starts
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let Some(mut starts) = taken else {
        return;
    };
    let mut shutdown = server.shutdown.subscribe();
    loop {
        tokio::select! {
            start = starts.recv() => match start {
                Some(start) => {
                    tokio::spawn(run_environment_install(Arc::clone(&server), start));
                }
                None => return,
            },
            () = wait_until_stopping(&mut shutdown) => return,
        }
    }
}

/// One install, until it ends or `job.cancel` cancels it. A cancel drops the install, its receiver and so the node's
/// stream, which stops uv.
async fn run_environment_install(server: Arc<Server>, start: DaemonTaskStart) {
    let DaemonTaskStart {
        job_id,
        node_id,
        request,
        cancelled,
    } = start;
    let mut shutdown = server.shutdown.subscribe();
    let end = tokio::select! {
        end = install_environment(&server, &job_id, &node_id, request) => end,
        _ = cancelled => None,
        // A stopping daemon drops the stream like a dead one would; the next start records RRS-J3005.
        () = wait_until_stopping(&mut shutdown) => None,
    };
    if let Some((state, problem)) = end {
        record_daemon_task_move(&server, &job_id, state, problem.as_ref()).await;
    }
    forget_install(&server, &job_id).await;
    wake_scheduler(&server);
}

/// Opens the stream, records `running`, then follows it to its end (see the top).
async fn install_environment(
    server: &Server,
    job_id: &str,
    node_id: &str,
    request: EnsureEnvironmentRequest,
) -> TaskEnd {
    let mut items = match ensure_environment_on_node(server, node_id, request).await {
        Ok(items) => items,
        Err(problem) => return Some((JobState::Failed, Some(problem))),
    };
    if !record_daemon_task_move(server, job_id, JobState::Running, None).await {
        return None;
    }
    let mut last_problem: Option<Diagnostic> = None;
    while let Some(item) = items.recv().await {
        match item {
            Ok(event) => {
                if let Some(end) = take_event(server, job_id, event, &mut last_problem) {
                    return Some(end);
                }
            }
            Err(problem) => return Some((JobState::Failed, Some(problem))),
        }
    }
    Some(end_without_info(last_problem, node_id))
}

/// A stream that ended without the ready info: `failed` with the last progress's diagnostic, else `RRS-N2002`
/// (contracts 4.4).
fn end_without_info(last_problem: Option<Diagnostic>, node_id: &str) -> (JobState, Option<Diagnostic>) {
    let problem = last_problem.unwrap_or_else(|| stream_ended(node_id));
    (JobState::Failed, Some(problem))
}

/// One item of the stream: progress is published (and its diagnostic kept), the info ends the task.
fn take_event(
    server: &Server,
    job_id: &str,
    event: EnsureEnvironmentEvent,
    last_problem: &mut Option<Diagnostic>,
) -> Option<(JobState, Option<Diagnostic>)> {
    if let Some(EnsurePayload::Progress(progress)) = &event.payload {
        if let Some(problem) = &progress.diagnostic {
            *last_problem = Some(diagnostic_from_proto(problem));
        }
        publish(&server.bus, progress_event(job_id, progress));
    }
    ends_ready(&event).then_some((JobState::Succeeded, None))
}

/// Whether the item is the end 4.4 names a success: the `EnvironmentInfo` with `ready` true. An info that isn't ready
/// isn't one: the task then ends as a stream without one would.
fn ends_ready(event: &EnsureEnvironmentEvent) -> bool {
    matches!(&event.payload, Some(EnsurePayload::Info(info)) if info.ready)
}

/// `job.progress` about the job: the fraction, and the state and message as one line (contracts 4.4).
fn progress_event(job_id: &str, progress: &EnvironmentProgress) -> BusEvent {
    let message = if progress.message.is_empty() {
        progress.state.clone()
    } else {
        format!("{}: {}", progress.state, progress.message)
    };
    BusEvent {
        bus_sequence: 0,
        event_type: JOB_PROGRESS_EVENT.to_string(),
        event_class: EventClass::Ephemeral as i32,
        subject_id: job_id.to_string(),
        source: DAEMON_SOURCE.to_string(),
        emitted_unix_ms: now_unix_ms(),
        payload: Some(EventPayload {
            payload: Some(Payload::JobProgress(JobProgress {
                fraction: progress.fraction,
                message,
            })),
        }),
    }
}

fn stream_ended(node_id: &str) -> Diagnostic {
    diagnostic(CODE_STREAM_ENDED, &[("node_id", node_id)])
}

/// `job.cancel` of a daemon task: records the row `cancelled` while it is live, then drops the task's stream. Returns
/// the row's state after it; None when the row can't be read.
pub async fn cancel_daemon_task(server: &Server, job_id: &str) -> Option<String> {
    record_daemon_task_move(server, job_id, JobState::Cancelled, None).await;
    if let Some(install) = forget_install(server, job_id).await {
        let _ = install.cancel.send(());
    }
    wake_scheduler(server);
    read_job(server, job_id).map(|row| row.state)
}

/// At start, before the scheduler's first pass: every live `daemon_task` row is `failed` with `RRS-J3005` (contracts
/// 4.4). Its stream died with the daemon, and it is never resubmitted.
pub async fn fail_leftover_daemon_tasks(server: &Server) {
    let rows = match daemon_task_rows(server) {
        Ok(rows) => rows,
        // Enough to log: this runs right after `replay_daemon_log` and `close_interrupted_commands` read and wrote the
        // same index (either failing stops the start), so a read failing here is a transient fault, and a row it
        // leaves live can still be ended by `job.cancel`. The next start sweeps it again.
        Err(problem) => {
            log_warn(
                "the daemon tasks a stop left couldn't be read",
                &[("code", &problem.code)],
            );
            return;
        }
    };
    let live = rows
        .into_iter()
        .filter(|row| parse_job_state(&row.state).is_some_and(|state| !is_terminal_job_state(state)));
    for row in live {
        let lost = diagnostic(CODE_LOST_WITH_DAEMON, &[("job_id", &row.job_id)]);
        record_daemon_task_move(server, &row.job_id, JobState::Failed, Some(&lost)).await;
    }
}

#[allow(clippy::result_large_err)]
fn daemon_task_rows(server: &Server) -> Result<Vec<JobRow>, Diagnostic> {
    let reader = open_index_reader(&server.store.index_readers).map_err(|error| first(store_failure(&error)))?;
    let rows = list_jobs(&reader, &JobFilter::default()).map_err(|error| first(store_failure(&error)))?;
    Ok(rows.into_iter().filter(|row| row.kind == DAEMON_TASK_KIND).collect())
}

fn first(mut diagnostics: Vec<Diagnostic>) -> Diagnostic {
    diagnostics.remove(0)
}

/// Takes an install out of the live ones: it ended or was cancelled, so a later install of its environment is a new
/// job.
async fn forget_install(server: &Server, job_id: &str) -> Option<LiveInstall> {
    server.scheduler.daemon_tasks.installs.lock().await.remove(job_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_task_row_is_starting_with_no_run() {
        let row = starting_row("job_1", "node_1");
        assert_eq!(row.kind, "daemon_task");
        assert_eq!(row.state, "starting");
        assert!(row.run_id.is_empty());
        assert_eq!(row.node_id, "node_1");
        assert!(row.error_code.is_empty());
    }

    // Review round 1 (M7): a stream that ends without the ready info fails with the last progress's diagnostic, else
    // RRS-N2002.
    #[test]
    fn a_stream_without_the_info_fails_with_the_last_problem_or_n2002() {
        let (state, problem) = end_without_info(None, "node_1");
        assert_eq!(state, JobState::Failed);
        assert_eq!(problem.map(|found| found.code).as_deref(), Some("RRS-N2002"));
        let hash = diagnostic("RRS-H2005", &[]);
        let (state, problem) = end_without_info(Some(hash), "node_1");
        assert_eq!(state, JobState::Failed);
        assert_eq!(problem.map(|found| found.code).as_deref(), Some("RRS-H2005"));
    }

    // Review round 2 (R5): a live install answers only another install of exactly its node and environment.
    #[test]
    fn a_live_install_answers_only_its_own_node_and_environment() {
        let live = |node_id: &str, environment_id: &str| LiveInstall {
            node_id: node_id.to_string(),
            environment_id: environment_id.to_string(),
            cancel: oneshot::channel().0,
        };
        let mut installs = HashMap::new();
        installs.insert("job_cpu".to_string(), live("node_1", "cpu"));
        assert_eq!(live_install_of(&installs, "node_1", "cpu").as_deref(), Some("job_cpu"));
        assert_eq!(
            live_install_of(&installs, "node_1", "cuda13"),
            None,
            "another environment, same node"
        );
        assert_eq!(
            live_install_of(&installs, "node_2", "cpu"),
            None,
            "same environment, another node"
        );
        assert_eq!(live_install_of(&HashMap::new(), "node_1", "cpu"), None);
    }

    #[test]
    fn only_a_ready_info_ends_the_install_succeeded() {
        let info = |ready: bool| EnsureEnvironmentEvent {
            payload: Some(EnsurePayload::Info(rastai_proto::node::v1::EnvironmentInfo {
                ready,
                ..Default::default()
            })),
        };
        assert!(ends_ready(&info(true)));
        assert!(!ends_ready(&info(false)));
        let progress = EnsureEnvironmentEvent {
            payload: Some(EnsurePayload::Progress(EnvironmentProgress::default())),
        };
        assert!(!ends_ready(&progress));
        assert!(!ends_ready(&EnsureEnvironmentEvent { payload: None }));
    }

    #[test]
    fn progress_is_the_state_and_message_as_one_line() {
        let progress = EnvironmentProgress {
            state: "downloading".to_string(),
            fraction: 0.5,
            message: "torch".to_string(),
            ..EnvironmentProgress::default()
        };
        let event = progress_event("job_1", &progress);
        assert_eq!(event.event_type, "job.progress");
        assert_eq!(event.event_class, EventClass::Ephemeral as i32);
        assert_eq!(event.subject_id, "job_1");
        let Some(Payload::JobProgress(sent)) = event.payload.and_then(|payload| payload.payload) else {
            panic!("not a job.progress payload");
        };
        assert_eq!(sent.message, "downloading: torch");
        assert!((sent.fraction - 0.5).abs() < f32::EPSILON);
        let bare = EnvironmentProgress {
            state: "ready".to_string(),
            ..EnvironmentProgress::default()
        };
        let Some(Payload::JobProgress(sent)) = progress_event("job_1", &bare)
            .payload
            .and_then(|payload| payload.payload)
        else {
            panic!("not a job.progress payload");
        };
        assert_eq!(sent.message, "ready");
    }
}
