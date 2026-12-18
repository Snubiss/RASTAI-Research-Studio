//! The self-test's crash window (contracts 4.4, "Applying the verdicts, and the job's final state" and "A node
//! killed mid-job"; change entry M2-20, "The L1 tests", (4)): kill -9 the daemon, and with it the embedded node,
//! after the node applied a `doctor_selftest` job's verdicts and before it recorded the job's final state.
//!
//! The node stops itself at `node.self_test.after_verdicts_applied`: the profile file already names the job, and its
//! `job.json` has no final state. After the restart the node finds the job's worker gone, applies the run log's
//! verdicts again (no GPU blamed) and finalizes the job from the log's `completed`; the file still names the job.
//! This box has no GPU, so the self-test is the CPU smoke check: the file's self-test time and job are what can be
//! checked, not a GPU verdict (the node's own tests cover those).

use std::path::Path;

use rastai_core::paths::hardware_profile_path;
use serde_json::{Value, json};

use crate::kill_matrix::checks::{check_no_worker_group_left, run_log, run_row, wait_until_run_indexed};
use crate::kill_matrix::commands::{execute_ok, wait_for_job_state};
use crate::kill_matrix::daemon_process::DaemonProcess;
use crate::kill_matrix::scenario::{Scenario, run_folder};

const PAUSE_POINT: &str = "node.self_test.after_verdicts_applied";

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
#[ignore = "needs the cpu environment (just env-cpu); just test-crash runs it"]
fn self_test_daemon_killed_between_the_verdicts_and_the_jobs_end_keeps_them() {
    let scenario = Scenario::new("selftest");
    let first = DaemonProcess::start(&scenario, Some(PAUSE_POINT));
    let answer = execute_ok(&scenario.paths, "system.doctor", &json!({}));
    let run_id = answer.result["run_id"].as_str().unwrap().to_string();
    let job_id = answer.job_id.clone();
    first.wait_until_paused(&scenario);

    let profile_path = hardware_profile_path(&scenario.paths);
    let applied = read_json(&profile_path);
    assert_eq!(applied["self_test"]["job_id"], job_id.as_str());
    assert!(applied["hardware"]["self_test_unix_ms"].as_str().is_some(), "{applied}");
    let job_file = read_json(&run_folder(&scenario.paths, &run_id).join("job.json"));
    assert_eq!(job_file["final_state"], "", "the pause is before the job's end");
    first.kill_9();

    let second = DaemonProcess::start(&scenario, None);
    wait_for_job_state(&scenario, &job_id, "succeeded");
    wait_until_run_indexed(&scenario, &run_id, "completed");
    let kept = read_json(&profile_path);
    assert_eq!(kept["self_test"]["job_id"], job_id.as_str());
    assert!(kept["hardware"]["self_test_unix_ms"].as_str().is_some(), "{kept}");
    // The training rows' after-row check counts metrics, which a CPU self-test writes none of: here the run's log is
    // indexed to its last record, and no worker group is left.
    let indexed = run_row(&scenario.paths, &run_id).unwrap();
    assert_eq!(
        indexed.acked_sequence,
        run_log(&scenario.paths, &run_id).last_sequence()
    );
    assert_eq!(indexed.kind, "doctor_selftest");
    check_no_worker_group_left(&scenario);
    second.stop(&scenario);
    scenario.finish();
}
