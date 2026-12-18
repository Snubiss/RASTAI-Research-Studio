//! A job waiting for its environment (contracts 4.4, "A job waiting for its environment"; flows/platform.md 1.3).
//!
//! - **The look.** Before the scheduler launches a queued job of a Python kind, it reads the node's
//!   `GetHardwareResponse.environments`, from at most one `GetHardware` call per node per pass (`PassEnvironments`),
//!   made only when that node has such a job queued. The job's environment is its `environment_id`, or the node's
//!   `HardwareProfile.backend` when that is empty.
//! - **The hold.** A job whose environment's one entry is `ready` false stays `queued`, with no `job.state_changed`
//!   record (9.1 has no move from `queued` to itself). The hold is carried by a `diagnostic.reported` record with
//!   `RRS-H2006` about the job, appended once per hold, and by this list in memory, which `job.list` and `job.get`
//!   read to show `RRS-H2006` as a queued job's `error_code`. The row's `error_code` stays `''`.
//! - **No time limit, no install on its own.** The user starts `system.env.install`; its end wakes the scheduler, and
//!   a later pass launches the job and drops it from the list. A restarted daemon's first pass checks every queued
//!   job again and rebuilds the list, with a new record per hold.
//! - **An id the node doesn't list** is still sent: the node refuses it with `RRS-N0004`, its backstop. A
//!   `GetHardware` that fails leaves the job queued for the next pass, without a hold: nothing could be launched on a
//!   node that doesn't answer.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};

use rastai_core::states::job_kind_name;
use rastai_core::wire::diagnostic_to_proto;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_warn;
use rastai_node::jobs::supervisor::PYTHON_JOB_KINDS;
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{DiagnosticReported, EventPayload, EventRecord};
use rastai_proto::node::v1::{EnvironmentInfo, GetHardwareResponse, JobSpec};
use rastai_store::index::runs::JobRow;

use crate::events::daemon_events::record_daemon_event;
use crate::nodes::node_links::get_hardware_on_node;
use crate::scheduler::launch::job_spec_of;
use crate::server_state::Server;

const DIAGNOSTIC_REPORTED_EVENT: &str = "diagnostic.reported";
/// The environment a job waits for (contracts 10.3).
pub const CODE_ENVIRONMENT_NOT_READY: &str = "RRS-H2006";

/// The jobs held for their environment now, by id.
#[derive(Debug, Default)]
pub struct EnvironmentHolds {
    held: Mutex<BTreeSet<String>>,
}

/// One scheduler pass's `GetHardware` answers, by node: None for a call that failed.
#[derive(Debug, Default)]
pub struct PassEnvironments {
    answers: HashMap<String, Option<GetHardwareResponse>>,
}

/// What the look decided for one queued job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentLook {
    /// Not a Python kind, or its environment is ready or not listed (the node decides): launch it.
    Launch,
    /// Its environment is listed `ready` false: hold it.
    Hold { environment_id: String },
    /// The node didn't answer `GetHardware`: leave it queued for the next pass.
    Wait,
}

/// Whether the job is held for its environment now: `job.list` and `job.get` show such a queued job's
/// `error_code` as `RRS-H2006`.
pub fn job_is_held_for_environment(server: &Server, job_id: &str) -> bool {
    lock_held(server).contains(job_id)
}

/// Keeps only the holds of jobs still queued, so the list never names a job that left the queue.
pub fn keep_holds_of(server: &Server, queued: &[JobRow]) {
    lock_held(server).retain(|job_id| queued.iter().any(|job| &job.job_id == job_id));
}

/// The look before a launch (see the top): true when the job may be launched now. A new hold is recorded once.
pub async fn may_launch(server: &Server, job: &JobRow, pass: &mut PassEnvironments) -> bool {
    match look_at_environment(server, job, pass).await {
        EnvironmentLook::Launch => {
            lock_held(server).remove(&job.job_id);
            true
        }
        EnvironmentLook::Hold { environment_id } => {
            let newly_held = lock_held(server).insert(job.job_id.clone());
            if newly_held {
                report_hold(server, job, &environment_id).await;
            }
            false
        }
        EnvironmentLook::Wait => false,
    }
}

async fn look_at_environment(server: &Server, job: &JobRow, pass: &mut PassEnvironments) -> EnvironmentLook {
    if !is_python_kind(&job.kind) {
        return EnvironmentLook::Launch;
    }
    // A spec that can't be read is the launch's to fail, with its reason.
    let Ok(spec) = job_spec_of(server, job) else {
        return EnvironmentLook::Launch;
    };
    let Some(hardware) = pass_hardware(server, &job.node_id, pass).await else {
        return EnvironmentLook::Wait;
    };
    environment_look(&spec, hardware)
}

/// The decision for one job's spec against its node's answer.
pub fn environment_look(spec: &JobSpec, hardware: &GetHardwareResponse) -> EnvironmentLook {
    let environment_id = if spec.environment_id.is_empty() {
        hardware
            .hardware
            .as_ref()
            .map(|profile| profile.backend.clone())
            .unwrap_or_default()
    } else {
        spec.environment_id.clone()
    };
    let entry: Option<&EnvironmentInfo> = hardware
        .environments
        .iter()
        .find(|info| info.environment_id == environment_id);
    match entry {
        Some(info) if !info.ready => EnvironmentLook::Hold { environment_id },
        _ => EnvironmentLook::Launch,
    }
}

/// The node's answer for this pass: one `GetHardware` call per node, the first time a job of it needs one.
async fn pass_hardware<'a>(
    server: &Server,
    node_id: &str,
    pass: &'a mut PassEnvironments,
) -> Option<&'a GetHardwareResponse> {
    pass_answer(node_id, pass, || get_hardware_on_node(server, node_id)).await
}

/// `pass_hardware` with the call given, so a test can count the calls: `ask` runs only for a node the pass hasn't
/// asked yet. A failed call is remembered too (as None, logged once), so the pass doesn't ask that node again.
async fn pass_answer<'a, Ask, Answer>(
    node_id: &str,
    pass: &'a mut PassEnvironments,
    ask: Ask,
) -> Option<&'a GetHardwareResponse>
where
    Ask: FnOnce() -> Answer,
    Answer: std::future::Future<Output = Result<GetHardwareResponse, Diagnostic>>,
{
    if !pass.answers.contains_key(node_id) {
        let answer = match ask().await {
            Ok(answer) => Some(answer),
            Err(problem) => {
                log_warn(
                    "a node's environments couldn't be read; its queued jobs wait for the next pass",
                    &[("node_id", node_id), ("code", &problem.code)],
                );
                None
            }
        };
        pass.answers.insert(node_id.to_string(), answer);
    }
    pass.answers.get(node_id).and_then(Option::as_ref)
}

fn is_python_kind(kind: &str) -> bool {
    PYTHON_JOB_KINDS
        .iter()
        .any(|python_kind| job_kind_name(*python_kind as i32) == kind)
}

/// The hold's one `diagnostic.reported` record about the job, in the daemon log (clients see it on the bus).
async fn report_hold(server: &Server, job: &JobRow, environment_id: &str) {
    let problem: Diagnostic = diagnostic(CODE_ENVIRONMENT_NOT_READY, &[("environment", environment_id)]);
    let reported = DiagnosticReported {
        diagnostic: Some(diagnostic_to_proto(&problem)),
        subject_id: job.job_id.clone(),
    };
    let record = EventRecord {
        run_id: job.run_id.clone(),
        job_id: job.job_id.clone(),
        event_type: DIAGNOSTIC_REPORTED_EVENT.to_string(),
        payload: Some(EventPayload {
            payload: Some(Payload::DiagnosticReported(reported)),
        }),
        ..EventRecord::default()
    };
    if let Err(error) = record_daemon_event(server, record).await {
        log_warn(
            "a job's environment hold couldn't be recorded",
            &[("job_id", &job.job_id), ("code", error.code())],
        );
    }
}

fn lock_held(server: &Server) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
    server
        .scheduler
        .environment_holds
        .held
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rastai_proto::common::v1::HardwareProfile;

    fn answer(backend: &str, environments: &[(&str, bool)]) -> GetHardwareResponse {
        GetHardwareResponse {
            hardware: Some(HardwareProfile {
                backend: backend.to_string(),
                ..HardwareProfile::default()
            }),
            telemetry: None,
            environments: environments
                .iter()
                .map(|(environment_id, ready)| EnvironmentInfo {
                    environment_id: (*environment_id).to_string(),
                    ready: *ready,
                    ..EnvironmentInfo::default()
                })
                .collect(),
        }
    }

    fn spec(environment_id: &str) -> JobSpec {
        JobSpec {
            environment_id: environment_id.to_string(),
            ..JobSpec::default()
        }
    }

    #[test]
    fn a_job_waits_only_for_a_listed_environment_that_isnt_ready() {
        let hold = |id: &str| EnvironmentLook::Hold {
            environment_id: id.to_string(),
        };
        let fresh = answer("cpu", &[("cpu", false)]);
        assert_eq!(environment_look(&spec("cpu"), &fresh), hold("cpu"));
        assert_eq!(environment_look(&spec(""), &fresh), hold("cpu"), "empty: the backend's");
        let ready = answer("cpu", &[("cpu", true)]);
        assert_eq!(environment_look(&spec(""), &ready), EnvironmentLook::Launch);
        assert_eq!(
            environment_look(&spec("rocm"), &fresh),
            EnvironmentLook::Launch,
            "an id the node doesn't list is sent, for the node's RRS-N0004"
        );
        let mixed = answer("cuda13", &[("cpu", true), ("cuda13", false)]);
        assert_eq!(environment_look(&spec(""), &mixed), hold("cuda13"));
        assert_eq!(environment_look(&spec("cpu"), &mixed), EnvironmentLook::Launch);
    }

    // Review round 1 (M10): at most one GetHardware per node per pass, a failed one included.
    #[tokio::test]
    async fn a_pass_asks_each_node_once() {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let mut pass = PassEnvironments::default();
        let ask = || async {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(answer("cpu", &[("cpu", false)]))
        };
        for _ in 0..3 {
            assert!(pass_answer("node_a", &mut pass, ask).await.is_some());
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let failing = || async {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(diagnostic("RRS-N2002", &[("node_id", "node_b")]))
        };
        for _ in 0..3 {
            assert!(pass_answer("node_b", &mut pass, failing).await.is_none());
        }
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "a failed answer is kept too"
        );
    }

    #[test]
    fn only_python_kinds_wait_for_an_environment() {
        assert!(is_python_kind("train"));
        assert!(is_python_kind("doctor_selftest"));
        assert!(!is_python_kind("download"));
        assert!(!is_python_kind("daemon_task"));
    }
}
