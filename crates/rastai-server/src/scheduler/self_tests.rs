//! The daemon's side of the `doctor_selftest` job (contracts 4.4, "The `doctor_selftest` job"; 6.7): submitting one
//! for `system.doctor` and for the automatic run, never two live ones for a node.
//!
//! - **One live self-test per node.** Under `Scheduler.launch_lock`, the daemon looks at its own `jobs` rows for the
//!   node: one of kind `doctor_selftest` that isn't final (a queued one included) is the answer, and no second job is
//!   submitted. The node's `ListJobs` is never the only source.
//! - **The job and its run.** A new run of kind `doctor_selftest` with its `run.json` and `runs` row, and a job whose
//!   spec leaves everything but the ids and the kind empty: the node fills in the GPUs from its environment pick.
//! - **The automatic run.** Once per connection, after the node's job list is recorded, the daemon reads the node's
//!   profile and submits a self-test when a detected GPU has no verdict. A CPU-only node, and one whose GPUs all
//!   have verdicts, gets none. The bound: once an automatic run for a node has ended `failed` or `cancelled`, the
//!   daemon submits no further automatic run for it until the daemon restarts (the node ids live in memory only);
//!   `system.doctor` is always allowed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::states::{is_terminal_job_state, parse_job_state};
use rastai_diag::diagnostic::Diagnostic;
use rastai_diag::logger::{log_info, log_warn};
use rastai_formats::documents::run_record::RunKind;
use rastai_proto::common::v1::{HardwareProfile, JobState};
use rastai_proto::node::v1::{JobKind, JobSpec};
use rastai_store::index::runs::{JobFilter, JobRow};

use crate::commands::context::core_failure;
use crate::commands::handlers::job::read_jobs;
use crate::nodes::node_links::get_hardware_on_node;
use crate::scheduler::launch::RunStart;
use crate::scheduler::queue::submit_job;
use crate::server_state::Server;

/// The job kind's and the run kind's name (contracts 9.1 and 9.5).
pub const DOCTOR_SELFTEST_KIND: &str = "doctor_selftest";

/// The node ids whose automatic self-test this daemon submitted, with the job, so the bound can read how it ended.
#[derive(Debug, Default)]
pub struct AutomaticSelfTests {
    jobs_by_node: Mutex<HashMap<String, String>>,
}

/// The self-test a submit answers with: the job and its run, and whether this call submitted it (false when it is
/// the node's live one, which another call made).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfTestJob {
    pub job_id: String,
    pub run_id: String,
    pub submitted: bool,
}

/// The node's live self-test, or a new one submitted (see the top). `project_id` is the caller's project, empty
/// outside one.
pub async fn submit_self_test(
    server: &Server,
    node_id: &str,
    project_id: &str,
) -> Result<SelfTestJob, Vec<Diagnostic>> {
    let _launching = server.scheduler.launch_lock.lock().await;
    if let Some(live) = live_self_test(server, node_id)? {
        return Ok(SelfTestJob {
            job_id: live.job_id,
            run_id: live.run_id,
            submitted: false,
        });
    }
    let run_id = new_id(IdPrefix::Run).map_err(|error| core_failure(&error))?;
    let spec = JobSpec {
        run_id: run_id.clone(),
        kind: JobKind::DoctorSelftest as i32,
        ..JobSpec::default()
    };
    let run = RunStart {
        project_id: project_id.to_string(),
        kind: RunKind::DoctorSelftest,
        recipe: String::new(),
        seed: None,
    };
    let job_id = submit_job(server, spec, node_id, Some(run)).await?;
    Ok(SelfTestJob {
        job_id,
        run_id,
        submitted: true,
    })
}

/// The node's `doctor_selftest` row that isn't final, if any: the daemon's own view (contracts 6.7).
pub fn live_self_test(server: &Server, node_id: &str) -> Result<Option<JobRow>, Vec<Diagnostic>> {
    let filter = JobFilter {
        node_id: node_id.to_string(),
        ..JobFilter::default()
    };
    let rows = read_jobs(server, &filter)?;
    Ok(rows
        .into_iter()
        .find(|row| row.kind == DOCTOR_SELFTEST_KIND && !row_is_final(row)))
}

fn row_is_final(row: &JobRow) -> bool {
    parse_job_state(&row.state).is_some_and(is_terminal_job_state)
}

// ---- The automatic run ----

/// After a node's job list is recorded: submits the automatic self-test when the node's profile lists a detected GPU
/// without a verdict, unless the bound holds (see the top). Runs in the background, so the connect doesn't wait on
/// the node's GetHardware.
pub fn start_automatic_self_test(server: &Arc<Server>, node_id: &str) {
    let server = Arc::clone(server);
    let node_id = node_id.to_string();
    tokio::spawn(async move {
        if let Err(problems) = run_automatic_self_test(&server, &node_id).await {
            let codes: Vec<String> = problems.iter().map(|problem| problem.code.clone()).collect();
            log_warn(
                "the automatic self-test couldn't be submitted",
                &[("node_id", &node_id), ("codes", &codes.join(", "))],
            );
        }
    });
}

async fn run_automatic_self_test(server: &Server, node_id: &str) -> Result<(), Vec<Diagnostic>> {
    if automatic_run_is_bounded(server, node_id)? {
        return Ok(());
    }
    let hardware = get_hardware_on_node(server, node_id)
        .await
        .map_err(|problem| vec![problem])?;
    let profile = hardware.hardware.unwrap_or_default();
    if !has_untested_gpu(&profile) {
        return Ok(());
    }
    let submitted = submit_self_test(server, node_id, "").await?;
    // Only a job this run submitted is the automatic one: a live `system.doctor` job the user started (and may cancel)
    // never bounds the automatic run.
    if !submitted.submitted {
        return Ok(());
    }
    remember_automatic_run(server, node_id, &submitted.job_id);
    log_info(
        "the automatic self-test was submitted",
        &[("node_id", node_id), ("job_id", &submitted.job_id)],
    );
    Ok(())
}

/// True when a detected GPU has no verdict (an `RRS-H4004` verdict counts as one).
pub fn has_untested_gpu(profile: &HardwareProfile) -> bool {
    profile
        .gpus
        .iter()
        .any(|gpu| !profile.self_tests.iter().any(|verdict| verdict.gpu_index == gpu.index))
}

/// True once this daemon's automatic run for the node ended `failed` or `cancelled`.
pub fn automatic_run_is_bounded(server: &Server, node_id: &str) -> Result<bool, Vec<Diagnostic>> {
    let Some(job_id) = automatic_job_of(server, node_id) else {
        return Ok(false);
    };
    let filter = JobFilter {
        node_id: node_id.to_string(),
        ..JobFilter::default()
    };
    let rows = read_jobs(server, &filter)?;
    let ended = rows
        .iter()
        .find(|row| row.job_id == job_id)
        .and_then(|row| parse_job_state(&row.state));
    Ok(matches!(ended, Some(JobState::Failed | JobState::Cancelled)))
}

fn automatic_job_of(server: &Server, node_id: &str) -> Option<String> {
    let jobs = lock_automatic(server);
    jobs.get(node_id).cloned()
}

/// Notes the node's newest automatic run; the bound reads how it ended.
pub fn remember_automatic_run(server: &Server, node_id: &str, job_id: &str) {
    let mut jobs = lock_automatic(server);
    jobs.insert(node_id.to_string(), job_id.to_string());
}

fn lock_automatic(server: &Server) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
    server
        .scheduler
        .automatic_self_tests
        .jobs_by_node
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rastai_proto::common::v1::{GpuInfo, SelfTestVerdict};

    fn gpu(index: u32) -> GpuInfo {
        GpuInfo {
            index,
            ..GpuInfo::default()
        }
    }

    fn verdict(gpu_index: u32) -> SelfTestVerdict {
        SelfTestVerdict {
            gpu_index,
            ..SelfTestVerdict::default()
        }
    }

    // The automatic run is for a detected GPU without a verdict: never for a CPU-only node, nor one whose GPUs all
    // have one (the pick's RRS-H4004 counts).
    #[test]
    fn only_a_gpu_without_a_verdict_asks_for_the_automatic_run() {
        assert!(!has_untested_gpu(&HardwareProfile::default()));
        let untested = HardwareProfile {
            gpus: vec![gpu(0), gpu(1)],
            self_tests: vec![verdict(0)],
            ..HardwareProfile::default()
        };
        assert!(has_untested_gpu(&untested));
        let all_tested = HardwareProfile {
            self_tests: vec![verdict(0), verdict(1)],
            ..untested
        };
        assert!(!has_untested_gpu(&all_tested));
    }
}
