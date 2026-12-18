//! The job queue (layout: rust-control-plane.md 8.3; flows/platform.md 5.1): `submit_job` records a job `queued`,
//! and `run_scheduler` launches queued jobs, first in, first out per node, whenever something may have changed.
//!
//! - **Queued jobs are rows**, so they survive a daemon restart: `submit_job` writes the run's `run.json` (with the
//!   job's `JobSpec`), its `runs` row and the job's `jobs` row, in that order, before it answers. The launch reads the
//!   spec back from `run.json` (launch.rs), so a job queued before a restart starts after it the same way.
//! - **One loop** launches every queued job whose node is ready: connected, with its `ListJobs` snapshot recorded
//!   after the connect (a pass asks again for a node whose snapshot failed). Before it launches, the pass resends
//!   the downloads a node restart lost (downloads.rs, M2-19), and a Python job whose environment the node lists
//!   `ready` false stays queued, held with `RRS-H2006` (environment_holds.rs, M2-19). It wakes on a submit, a connect,
//!   a job's end and a daemon task's end (`wake_scheduler`), and every `SCHEDULER_TICK_SECONDS` in case a wake was
//!   missed. `daemon_task` rows are never in its queue: the daemon code that holds the task moves them
//!   (daemon_tasks.rs).
//! - **The job lock** (`Scheduler.job_state_lock`) is held while job states are compared and recorded and while a
//!   run's end is settled (nodes/reconcile.rs), so a heartbeat, a launch and a settle never record one move twice.
//!   It is never held across a node call, so a heartbeat never waits on a `StartJob` that takes long.
//! - **The launch lock** (`Scheduler.launch_lock`) is held by a launch from its queue check to its recorded answer,
//!   `StartJob` included (launch.rs). The cancel of a queued job and a run's settle take it before the job lock, so
//!   neither lands while a node may be starting the job.
//!
//! The job is the generated `JobSpec` (contracts 2.4 rule 3); there is no second job struct.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::states::{job_kind_name, job_state_name, run_kind_name};
use rastai_core::time::now_unix_ms;
use rastai_diag::diagnostic::Diagnostic;
use rastai_diag::logger::log_warn;
use rastai_proto::common::v1::JobState;
use rastai_proto::node::v1::JobSpec;
use rastai_store::index::reads::open_index_reader;
use rastai_store::index::runs::{JobFilter, JobRow, RunRow, list_jobs};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;
use tokio::sync::Notify;

use crate::commands::context::{core_failure, store_failure};
use crate::nodes::reconcile::list_jobs_of_waiting_nodes;
use crate::scheduler::daemon_tasks::{DAEMON_TASK_KIND, DaemonTasks, new_daemon_tasks};
use crate::scheduler::downloads::{DownloadPlans, resubmit_lost_downloads};
use crate::scheduler::environment_holds::{EnvironmentHolds, PassEnvironments, keep_holds_of, may_launch};
use crate::scheduler::launch::{RunStart, launch_job, write_run_record};
use crate::scheduler::placement::node_is_ready;
use crate::scheduler::self_tests::AutomaticSelfTests;
use crate::server_state::Server;
use crate::shutdown::wait_until_stopping;

/// How often the loop looks at the queue without being woken: a safety net, since every change that can let a job
/// start wakes it.
const SCHEDULER_TICK_SECONDS: u64 = 5;
/// `runs.state` of a run that has been recorded but whose job hasn't written a record yet (contracts 9.5).
const RUN_CREATED_STATE: &str = "created";

/// The scheduler's shared parts, a field of `Server`.
pub struct Scheduler {
    /// Wakes `run_scheduler`: a job was submitted, a node connected, or a job ended.
    pub wake: Notify,
    /// Held while job states are compared and recorded, and while a run's end is settled (see the top).
    pub job_state_lock: tokio::sync::Mutex<()>,
    /// Held by a launch across its `StartJob`; taken before `job_state_lock` when both are needed (see the top).
    pub launch_lock: tokio::sync::Mutex<()>,
    /// The automatic self-tests this daemon submitted, for their bound (self_tests.rs, contracts 4.4).
    pub automatic_self_tests: AutomaticSelfTests,
    /// The plans of this daemon's download jobs, for the payload check of their `download.finished` (downloads.rs).
    pub downloads: DownloadPlans,
    /// The job whose `StartJob` is in flight, empty when none: one at a time, under `launch_lock`. Its row is still
    /// `queued` until the answer is recorded, but the node already runs it (`job_is_in_launch`).
    pub job_in_launch: std::sync::Mutex<String>,
    /// The queued jobs held for their environment (`RRS-H2006`), which `job.list` and `job.get` read.
    pub environment_holds: EnvironmentHolds,
    /// The daemon's own `daemon_task` jobs: their loop's channel and their live installs.
    pub daemon_tasks: DaemonTasks,
    /// Seconds between passes nobody woke: `SCHEDULER_TICK_SECONDS`, or a test's `DaemonOptions.scheduler_tick_seconds`
    /// (a test that proves a wake sets it long, so only the wake can start the pass it waits for).
    pub tick_seconds: AtomicU64,
}

pub fn new_scheduler() -> Scheduler {
    Scheduler {
        wake: Notify::new(),
        job_state_lock: tokio::sync::Mutex::new(()),
        launch_lock: tokio::sync::Mutex::new(()),
        automatic_self_tests: AutomaticSelfTests::default(),
        downloads: DownloadPlans::default(),
        job_in_launch: std::sync::Mutex::new(String::new()),
        environment_holds: EnvironmentHolds::default(),
        daemon_tasks: new_daemon_tasks(),
        tick_seconds: AtomicU64::new(SCHEDULER_TICK_SECONDS),
    }
}

/// Names the job whose `StartJob` is in flight (empty: none).
pub fn set_job_in_launch(server: &Server, job_id: &str) {
    let mut in_launch = server
        .scheduler
        .job_in_launch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    job_id.clone_into(&mut in_launch);
}

/// The mark of the job whose `StartJob` is in flight: made by `mark_job_in_launch`, cleared when dropped, so a launch
/// that fails, returns early, panics or whose future is dropped never leaves a job marked (a marked queued download
/// gets its token from `GetSecret`).
pub struct JobInLaunch<'a> {
    server: &'a Server,
}

/// Marks the job as in launch until the returned mark is dropped.
pub fn mark_job_in_launch<'a>(server: &'a Server, job_id: &str) -> JobInLaunch<'a> {
    set_job_in_launch(server, job_id);
    JobInLaunch { server }
}

impl Drop for JobInLaunch<'_> {
    fn drop(&mut self) {
        set_job_in_launch(self.server, "");
    }
}

/// True while the daemon has sent this job's `StartJob` and not yet recorded the answer: the node may already run it.
/// A node-native download asks `GetSecret` at once, inside that window (contracts 4.9: a starting job gets the token).
pub fn job_is_in_launch(server: &Server, job_id: &str) -> bool {
    let in_launch = server
        .scheduler
        .job_in_launch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    !job_id.is_empty() && *in_launch == job_id
}

/// Asks the scheduler loop to look at the queue now. It never waits.
pub fn wake_scheduler(server: &Server) {
    server.scheduler.wake.notify_one();
}

/// Records a new job `queued` on `node_id` and returns its id, which it also writes into `spec.job_id`. With `run`,
/// the job starts a new run: its `run.json` and `runs` row (state `created`) are written first.
pub async fn submit_job(
    server: &Server,
    mut spec: JobSpec,
    node_id: &str,
    run: Option<RunStart>,
) -> Result<String, Vec<Diagnostic>> {
    spec.job_id = new_id(IdPrefix::Job).map_err(|error| core_failure(&error))?;
    let mut writes = Vec::new();
    if let Some(run) = run {
        // One reading of the clock for run.json and the row, so a rebuild gives the row this same time.
        let created_unix_ms = now_unix_ms();
        let record_hash =
            write_run_record(&server.paths, &spec, &run, created_unix_ms).map_err(|problem| vec![problem])?;
        let row = new_run_row(&spec, node_id, &run, record_hash, created_unix_ms);
        writes.push(IndexWrite::UpsertRun(row));
    }
    writes.push(IndexWrite::UpsertJob(queued_job_row(&spec, node_id)));
    write_index(&server.store.index, IndexWrite::Batch(writes))
        .await
        .map_err(|error| store_failure(&error))?;
    wake_scheduler(server);
    Ok(spec.job_id)
}

/// Launches queued jobs until the daemon stops.
pub async fn run_scheduler(server: Arc<Server>) {
    let mut shutdown = server.shutdown.subscribe();
    loop {
        // A node's job list is recorded before anything is launched or resent on it (contracts 4.4).
        list_jobs_of_waiting_nodes(&server).await;
        resubmit_lost_downloads(&server).await;
        launch_queued_jobs(&server).await;
        tokio::select! {
            () = server.scheduler.wake.notified() => {}
            () = tokio::time::sleep(scheduler_tick(&server)) => {}
            () = wait_until_stopping(&mut shutdown) => return,
        }
    }
}

fn scheduler_tick(server: &Server) -> Duration {
    Duration::from_secs(server.scheduler.tick_seconds.load(Ordering::Relaxed))
}

/// Every queued job whose node is connected and whose environment isn't held, oldest first. A job whose node isn't
/// ready stays queued for the next pass; one whose environment the node lists `ready` false is held (`RRS-H2006`).
async fn launch_queued_jobs(server: &Arc<Server>) {
    let queued = match queued_jobs(server) {
        Ok(queued) => queued,
        Err(problem) => {
            log_warn("the job queue can't be read", &[("code", &problem.code)]);
            return;
        }
    };
    keep_holds_of(server, &queued);
    let mut pass = PassEnvironments::default();
    for job in queued {
        if *server.shutdown.borrow() {
            return;
        }
        if node_is_ready(server, &job.node_id) && may_launch(server, &job, &mut pass).await {
            launch_job(server, &job).await;
        }
    }
}

/// The queued jobs, oldest first: ids begin with the time they were made (contracts 8.6).
#[allow(clippy::result_large_err)]
fn queued_jobs(server: &Server) -> Result<Vec<JobRow>, Diagnostic> {
    let reader = open_index_reader(&server.store.index_readers).map_err(|error| first(store_failure(&error)))?;
    let filter = JobFilter {
        state: job_state_name(JobState::Queued).to_string(),
        ..JobFilter::default()
    };
    let mut jobs = list_jobs(&reader, &filter).map_err(|error| first(store_failure(&error)))?;
    // A daemon task is written `starting` and is never the queue's (daemon_tasks.rs); the filter keeps it so.
    jobs.retain(|job| job.kind != DAEMON_TASK_KIND);
    jobs.reverse();
    Ok(jobs)
}

fn first(mut diagnostics: Vec<Diagnostic>) -> Diagnostic {
    diagnostics.remove(0)
}

fn new_run_row(spec: &JobSpec, node_id: &str, run: &RunStart, record_hash: String, created_unix_ms: i64) -> RunRow {
    RunRow {
        run_id: spec.run_id.clone(),
        kind: run_kind_name(run.kind),
        state: RUN_CREATED_STATE.to_string(),
        project_id: run.project_id.clone(),
        node_id: node_id.to_string(),
        parent_run_id: String::new(),
        record_hash,
        acked_sequence: 0,
        created_unix_ms,
        finished_unix_ms: None,
        pinned: false,
        // UpsertRun never writes it: a new run takes the column's default (store layout 6.4).
        archive_state: String::new(),
    }
}

/// The `queued` row of a new job, as `submit_job` writes it.
pub fn queued_job_row(spec: &JobSpec, node_id: &str) -> JobRow {
    JobRow {
        job_id: spec.job_id.clone(),
        run_id: spec.run_id.clone(),
        node_id: node_id.to_string(),
        kind: job_kind_name(spec.kind),
        state: job_state_name(JobState::Queued).to_string(),
        pid: None,
        process_group_id: None,
        exit_code: None,
        error_code: String::new(),
    }
}
