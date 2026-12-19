//! `rastai doctor` while it waits for its `doctor_selftest` job (contracts 6.7, "Progress"; 4.4). A self-test can
//! take minutes, so the CLI is never silent that long:
//!
//! - **Each GPU.** One line when its `hardware.gpu_self_test_begun` arrives (`GPU 1: testing`), and one when its
//!   `hardware.gpu_self_tested` arrives (`GPU 1: passed`, or the verdict's code and message). These are the run's
//!   own records, which the daemon publishes as it indexes them; the CLI subscribes to them before `Execute` (as it
//!   does to the job's events, so none is missed) and keeps the ones of the job's run.
//! - **Each relaunch.** The node's `job.progress` when it kills or loses a launch and starts the next, which the
//!   generic follower prints already (follow.rs).
//! - **A job still queued.** It has no begun record to print, so `job.get` is read when the wait starts and every
//!   `JOB_WAIT_POLL_SECONDS` while the job is `queued` (a read that fails is skipped), and its `error_code` (`RRS-H2006` while the environment is
//!   held) is printed once, and again only when the code changes. The row has no values for the catalog message's
//!   placeholders, so the line gives the catalog title and fix text, as the follower does for any row it reads.
//! - **The end.** The node applies the verdicts before it reports the job's end, so once the job has ended the
//!   CLI reads `system.hardware` and prints each GPU's verdict, or `not tested`. The job's state decides the exit
//!   code (layout 9.5); a `system.hardware` that can't be read is reported with the job's own diagnostics. A job
//!   that ended before it ran (failed or cancelled while `queued` or `starting`) tested nothing, so the profile's
//!   verdicts are an earlier run's: the CLI says no self-test ran instead of printing them.
//!
//! A verdict's message is text the node kept from the worker (it cleans it, contracts 4.4); control characters are
//! dropped again here before it reaches the terminal.

use std::collections::BTreeSet;
use std::time::Duration;

use rastai_core::proto_json::hardware_profile_from_json;
use rastai_core::wire::diagnostic_from_proto;
use rastai_diag::catalog::find_entry;
use rastai_diag::diagnostic::Diagnostic;
use rastai_formats::commands::job::JobSummary;
use rastai_formats::commands::system::{SystemDoctorResult, SystemHardwareArgs, SystemHardwareResult};
use rastai_proto::commands::v1::{ExecuteRequest, ExecuteResponse};
use rastai_proto::common::v1::{HardwareProfile, SelfTestVerdict};
use rastai_proto::events::v1::BusEvent;
use rastai_proto::events::v1::event_payload::Payload;
use serde_json::{Value, json};

use crate::daemon_client::{DaemonClient, execute};
use crate::error::CliError;
use crate::exit_codes::never_started;
use crate::follow::{EventStream, follow_job_and_self_test, job_get_request, job_of_result};
use crate::output::{OutputSettings, print_line};
use crate::verbs::VerbOutcome;

/// The command `rastai doctor` runs (contracts 15.1, `ALIASES`).
pub const DOCTOR_COMMAND_ID: &str = "system.doctor";
/// The self-test's records the CLI subscribes to beside the job's events (contracts 7.3).
pub const SELF_TEST_EVENT_TYPES: &[&str] = &[GPU_SELF_TEST_BEGUN, GPU_SELF_TESTED];
/// How often `job.get` is read while the job is `queued` (contracts 15.10).
pub const JOB_WAIT_POLL_SECONDS: u64 = 2;
const GPU_SELF_TEST_BEGUN: &str = "hardware.gpu_self_test_begun";
const GPU_SELF_TESTED: &str = "hardware.gpu_self_tested";
const HARDWARE_COMMAND_ID: &str = "system.hardware";
const QUEUED_STATE: &str = "queued";
const PASSED: &str = "passed";
const TESTING: &str = "testing";
const NOT_TESTED: &str = "not tested";
const NO_GPU_LINE: &str = "no GPU on this node: only the CPU environment was checked";
const NO_SELF_TEST_LINE: &str = "no self-test ran: the job ended before it started";

/// Follows the doctor's job (see the top) and prints the verdicts at its end.
pub async fn follow_doctor(
    client: &DaemonClient,
    events: EventStream,
    response: &ExecuteResponse,
    settings: OutputSettings,
) -> Result<VerbOutcome, CliError> {
    let result: SystemDoctorResult = serde_json::from_str(&response.result_json).unwrap_or_default();
    let job_id = response.job_id.clone();
    let poller = tokio::spawn(report_while_queued(client.clone(), job_id.clone(), settings));
    let followed = follow_job_and_self_test(events, &job_id, Some(&result.run_id), settings).await;
    poller.abort();
    // abort() doesn't wait on a multi-thread runtime: a poller between its answer and its line could still print
    // a hold line after the verdicts.
    let _ = poller.await;
    let outcome = followed?;
    if ended_before_it_ran(&outcome) {
        print_line(settings, NO_SELF_TEST_LINE, &json!({"self_test_ran": false}));
        return Ok(outcome);
    }
    Ok(print_verdicts(client, &result.node_id, outcome, settings).await)
}

/// A job that ended from `queued` or `starting`: no GPU was tested, whatever the profile holds.
fn ended_before_it_ran(outcome: &VerbOutcome) -> bool {
    match outcome {
        VerbOutcome::JobEnded { from_state, .. } => never_started(*from_state),
        _ => false,
    }
}

// ---- While the job runs ----

/// Prints a self-test record of the job's run; false for any other event.
pub fn print_self_test_event(event: &BusEvent, run_id: &str, settings: OutputSettings) -> bool {
    if event.subject_id != run_id {
        return false;
    }
    match event.payload.as_ref().and_then(|payload| payload.payload.as_ref()) {
        Some(Payload::HardwareGpuSelfTestBegun(begun)) => {
            let value = json!({"event_type": GPU_SELF_TEST_BEGUN, "gpu_index": begun.gpu_index});
            print_line(settings, &format!("GPU {}: {TESTING}", begun.gpu_index), &value);
            true
        }
        Some(Payload::HardwareGpuSelfTested(verdict)) => {
            let mut value = verdict_value(verdict.gpu_index, Some(verdict));
            value["event_type"] = Value::from(GPU_SELF_TESTED);
            print_line(settings, &verdict_line(verdict.gpu_index, Some(verdict)), &value);
            true
        }
        _ => false,
    }
}

/// Reads `job.get` now and every `JOB_WAIT_POLL_SECONDS` while the job is `queued`, printing its code when it
/// changes. Stops once the job has left `queued`; a read that fails is skipped, so one dropped answer doesn't end
/// the hold lines for the rest of the wait (the follower aborts this loop when the job ends).
async fn report_while_queued(client: DaemonClient, job_id: String, settings: OutputSettings) {
    let mut shown_code = String::new();
    loop {
        if let Some(job) = read_job(&client, &job_id).await {
            if job.state != QUEUED_STATE {
                return;
            }
            if let Some((text, value)) = hold_line(&job, &shown_code) {
                print_line(settings, &text, &value);
            }
            shown_code.clone_from(&job.error_code);
        }
        tokio::time::sleep(Duration::from_secs(JOB_WAIT_POLL_SECONDS)).await;
    }
}

/// The job's row, or None when `job.get` can't be read or refuses.
async fn read_job(client: &DaemonClient, job_id: &str) -> Option<JobSummary> {
    let response = execute(client, &job_get_request(job_id)).await.ok()?;
    if !response.ok {
        return None;
    }
    job_of_result(&response.result_json)
}

/// The line for a queued job's code, when it is one and differs from the last one shown.
pub fn hold_line(job: &JobSummary, shown_code: &str) -> Option<(String, Value)> {
    if job.error_code.is_empty() || job.error_code == shown_code {
        return None;
    }
    let entry = find_entry(&job.error_code);
    let title = entry.map(|entry| entry.title).unwrap_or_default();
    let fix_text = entry.map(|entry| entry.fix_text).unwrap_or_default();
    let mut text = format!("{} {QUEUED_STATE}: {} {title}", job.job_id, job.error_code);
    if !fix_text.is_empty() {
        text = format!("{text} {fix_text}");
    }
    let value = json!({"job": job, "title": title, "fix_text": fix_text});
    Some((text, value))
}

// ---- The end ----

/// Prints each GPU's verdict from `system.hardware`. A read that fails adds its diagnostics to the outcome's.
async fn print_verdicts(
    client: &DaemonClient,
    node_id: &str,
    outcome: VerbOutcome,
    settings: OutputSettings,
) -> VerbOutcome {
    match read_profile(client, node_id).await {
        Ok(profile) => {
            for (text, value) in verdict_lines(&profile) {
                print_line(settings, &text, &value);
            }
            outcome
        }
        Err(problems) => with_diagnostics(outcome, problems),
    }
}

async fn read_profile(client: &DaemonClient, node_id: &str) -> Result<HardwareProfile, Vec<Diagnostic>> {
    let arguments = SystemHardwareArgs {
        node_id: node_id.to_string(),
    };
    let request = ExecuteRequest {
        command_id: HARDWARE_COMMAND_ID.to_string(),
        arguments_json: serde_json::to_string(&arguments).unwrap_or_default(),
        ..ExecuteRequest::default()
    };
    let response = match execute(client, &request).await {
        Ok(response) => response,
        Err(error) => return Err(error.diagnostics().to_vec()),
    };
    if !response.ok {
        return Err(response.diagnostics.iter().map(diagnostic_from_proto).collect());
    }
    let result: SystemHardwareResult = serde_json::from_str(&response.result_json).unwrap_or_default();
    Ok(hardware_profile_from_json(&result.hardware).unwrap_or_default())
}

fn with_diagnostics(outcome: VerbOutcome, problems: Vec<Diagnostic>) -> VerbOutcome {
    match outcome {
        VerbOutcome::JobEnded {
            job_id,
            final_state,
            from_state,
            mut diagnostics,
        } => {
            diagnostics.extend(problems);
            VerbOutcome::JobEnded {
                job_id,
                final_state,
                from_state,
                diagnostics,
            }
        }
        other => other,
    }
}

/// One line per GPU of the profile, ascending: its verdict, or `not tested`. A node with no GPU says so.
pub fn verdict_lines(profile: &HardwareProfile) -> Vec<(String, Value)> {
    let mut indices: BTreeSet<u32> = profile.gpus.iter().map(|gpu| gpu.index).collect();
    indices.extend(profile.self_tests.iter().map(|verdict| verdict.gpu_index));
    if indices.is_empty() {
        return vec![(NO_GPU_LINE.to_string(), json!({"gpus": []}))];
    }
    indices
        .into_iter()
        .map(|gpu_index| {
            let verdict = profile.self_tests.iter().find(|verdict| verdict.gpu_index == gpu_index);
            (verdict_line(gpu_index, verdict), verdict_value(gpu_index, verdict))
        })
        .collect()
}

/// `GPU 1: passed`, `GPU 1: RRS-H1003 <message>`, or `GPU 1: not tested`.
pub fn verdict_line(gpu_index: u32, verdict: Option<&SelfTestVerdict>) -> String {
    let Some(verdict) = verdict else {
        return format!("GPU {gpu_index}: {NOT_TESTED}");
    };
    match &verdict.diagnostic {
        None => format!("GPU {gpu_index}: {PASSED}"),
        Some(found) => format!("GPU {gpu_index}: {} {}", found.code, printable(&found.message)),
    }
}

fn verdict_value(gpu_index: u32, verdict: Option<&SelfTestVerdict>) -> Value {
    let Some(verdict) = verdict else {
        return json!({"gpu_index": gpu_index, "tested": false});
    };
    let (code, message) = match &verdict.diagnostic {
        Some(found) => (found.code.clone(), printable(&found.message)),
        None => (String::new(), String::new()),
    };
    json!({"gpu_index": gpu_index, "tested": true, "usable": verdict.usable, "code": code, "message": message})
}

/// The text without control characters, so a message can't write escape sequences to the terminal.
fn printable(text: &str) -> String {
    text.chars().filter(|character| !character.is_control()).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rastai_proto::common::v1::{Diagnostic as ProtoDiagnostic, GpuInfo};
    use rastai_proto::events::v1::{EventPayload, GpuSelfTestBegun};

    fn verdict(gpu_index: u32, code: Option<&str>, message: &str) -> SelfTestVerdict {
        SelfTestVerdict {
            gpu_index,
            usable: code.is_none(),
            diagnostic: code.map(|code| ProtoDiagnostic {
                code: code.to_string(),
                message: message.to_string(),
                ..ProtoDiagnostic::default()
            }),
        }
    }

    // 6.7's lines: `GPU 1: passed`, or the verdict's code and message; `not tested` for a GPU without one. A message
    // loses its control characters.
    #[test]
    fn each_gpu_line_names_its_verdict() {
        assert_eq!(verdict_line(1, Some(&verdict(1, None, ""))), "GPU 1: passed");
        let timed_out = verdict(1, Some("RRS-H1003"), "took too long\u{1b}[2J");
        assert_eq!(verdict_line(1, Some(&timed_out)), "GPU 1: RRS-H1003 took too long[2J");
        assert_eq!(verdict_line(2, None), "GPU 2: not tested");
    }

    // The final list has one line per detected GPU, ascending, `not tested` where there is no verdict; a node with
    // no GPU says so instead of printing nothing.
    #[test]
    fn the_final_list_has_every_gpu() {
        let profile = HardwareProfile {
            gpus: vec![
                GpuInfo {
                    index: 2,
                    ..GpuInfo::default()
                },
                GpuInfo {
                    index: 0,
                    ..GpuInfo::default()
                },
            ],
            self_tests: vec![verdict(0, None, "")],
            ..HardwareProfile::default()
        };
        let lines: Vec<String> = verdict_lines(&profile).into_iter().map(|(text, _)| text).collect();
        assert_eq!(lines, ["GPU 0: passed", "GPU 2: not tested"]);
        let cpu_only: Vec<String> = verdict_lines(&HardwareProfile::default())
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(cpu_only, [NO_GPU_LINE]);
    }

    fn queued(code: &str) -> JobSummary {
        JobSummary {
            job_id: "job_a".to_string(),
            state: QUEUED_STATE.to_string(),
            error_code: code.to_string(),
            ..JobSummary::default()
        }
    }

    // A held job's code is printed once, and again only when it changes; no code, no line.
    #[test]
    fn a_hold_is_printed_once_and_again_only_when_its_code_changes() {
        let (text, value) = hold_line(&queued("RRS-H2006"), "").unwrap();
        assert!(text.starts_with("job_a queued: RRS-H2006 "), "{text}");
        assert!(text.contains(find_entry("RRS-H2006").unwrap().fix_text), "{text}");
        assert_eq!(value["job"]["error_code"], "RRS-H2006");
        assert!(hold_line(&queued("RRS-H2006"), "RRS-H2006").is_none());
        assert!(hold_line(&queued("RRS-S3001"), "RRS-H2006").is_some());
        assert!(hold_line(&queued(""), "RRS-H2006").is_none());
    }

    // Only the records of the job's own run are printed.
    #[test]
    fn only_the_jobs_run_records_are_printed() {
        let begun = |run_id: &str| BusEvent {
            subject_id: run_id.to_string(),
            payload: Some(EventPayload {
                payload: Some(Payload::HardwareGpuSelfTestBegun(GpuSelfTestBegun { gpu_index: 1 })),
            }),
            ..BusEvent::default()
        };
        let settings = OutputSettings {
            json: true,
            verbose: false,
        };
        assert!(print_self_test_event(&begun("run_a"), "run_a", settings));
        assert!(!print_self_test_event(&begun("run_b"), "run_a", settings));
    }
}
