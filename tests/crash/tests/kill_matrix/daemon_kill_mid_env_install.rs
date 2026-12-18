//! The environment install's row (contracts 4.4, "`daemon_task` jobs are the daemon's own" and "`EnsureEnvironment`
//! from the daemon"; M2-19 part B): kill -9 the daemon, and with it the embedded node that runs uv, while
//! `system.env.install`'s `daemon_task` job holds the sync. The task's stream died with the daemon, so the restarted
//! daemon records the live row `failed` with `RRS-J3005` before its scheduler's first pass and never sends it again.
//! The uv the kill left running is M2-16's kill -9 row 5: the next ensure kills it from its sync record, deletes the
//! folder without a marker and syncs again, here through a second `system.env.install` that succeeds.
//!
//! The bundle is the repository's `environments.json` and cpu project with a stand-in uv that, while `uv-mode` says
//! `stall`, writes part of the environment and sleeps as the same process (so the kill lands mid-sync however fast the
//! machine is), and otherwise writes a stand-in `bin/python` that prints a passing check line. The daemon reaches it
//! through `RASTAI_TEST_UV_BUNDLE`, which only a debug `rastai` reads. The scenario's developer `cpu-dev` link is
//! removed first, so the cpu environment isn't ready.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rastai_core::paths::environments_dir;
use serde_json::json;

use crate::kill_matrix::checks::{assert_catalog_code, job_failure};
use crate::kill_matrix::commands::{execute_ok, job_summary, wait_for_job_state};
use crate::kill_matrix::daemon_process::DaemonProcess;
use crate::kill_matrix::processes::{has_exited, kill_process};
use crate::kill_matrix::scenario::Scenario;

/// The repository's bundle files, relative to this crate.
const REPOSITORY_ENVS: &str = "../../python/envs";
const BUNDLE_FOLDER: &str = "uv-bundle";
const EXECUTABLE_MODE: u32 = 0o755;
const LOST_CODE: &str = "RRS-J3005";
const CHECK_LINE: &str = r#"{"format_version": 1, "python_version": "3.12.3", "torch_version": "2.14.1+cpu", "backend": "cpu", "backend_version": "", "visible_devices": []}"#;

/// The uv the kill leaves running, killed when the row ends whichever way it ends.
struct LeftUv {
    pid: u32,
}

impl Drop for LeftUv {
    fn drop(&mut self) {
        if !has_exited(self.pid) {
            kill_process(self.pid);
        }
    }
}

#[test]
#[ignore = "needs the debug rastai binary; just test-crash runs it"]
fn env_install_daemon_killed_mid_sync_fails_with_j3005_and_is_never_resent() {
    let scenario = Scenario::new("env");
    std::fs::remove_dir_all(environments_dir(&scenario.paths)).unwrap();
    let bundle = write_bundle(&scenario.folder);
    set_uv_mode(&bundle, "stall");
    let first = DaemonProcess::start_with_uv_bundle(&scenario, &bundle);
    let answer = execute_ok(&scenario.paths, "system.env.install", &json!({ "backend": "cpu" }));
    let lost_job_id = answer.job_id.clone();
    assert!(!lost_job_id.is_empty(), "{:?}", answer.result);
    wait_for_job_state(&scenario, &lost_job_id, "running");
    let pid_file = bundle.join("uv-pid.txt");
    scenario.wait_until("the stand-in uv to stall mid-sync", || pid_file.exists());
    let left_uv = LeftUv {
        pid: std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap(),
    };
    first.kill_9();
    assert!(
        !has_exited(left_uv.pid),
        "uv outlives a kill -9 of its node (M2-16 kill -9 row 5)"
    );

    set_uv_mode(&bundle, "succeed");
    let second = DaemonProcess::start_with_uv_bundle(&scenario, &bundle);
    // The sweep runs before the daemon serves, so the row is already final.
    let lost = job_summary(&scenario.paths, &lost_job_id);
    assert_eq!(lost["state"], "failed", "{lost}");
    assert_eq!(lost["error_code"], LOST_CODE);
    assert_catalog_code(LOST_CODE, "the lost install");
    assert_eq!(job_failure(&scenario.paths, &lost_job_id).unwrap().code, LOST_CODE);
    let listed = execute_ok(&scenario.paths, "job.list", &json!({}));
    let jobs = listed.result["jobs"].as_array().cloned().unwrap_or_default();
    assert_eq!(jobs.len(), 1, "never resent: {jobs:?}");

    let again = execute_ok(&scenario.paths, "system.env.install", &json!({ "backend": "cpu" }));
    assert_ne!(again.job_id, lost_job_id);
    wait_for_job_state(&scenario, &again.job_id, "succeeded");
    assert!(has_exited(left_uv.pid), "the next ensure killed the uv the kill left");
    let environments = execute_ok(&scenario.paths, "system.env.list", &json!({}));
    assert_eq!(
        environments.result["environments"][0]["ready"], true,
        "{:?}",
        environments.result
    );
    second.stop(&scenario);
    drop(left_uv);
    scenario.finish();
}

/// The bundle folder `RASTAI_TEST_UV_BUNDLE` names: `envs/` (environments.json and the cpu project) and the stand-ins.
fn write_bundle(folder: &Path) -> PathBuf {
    let bundle = folder.join(BUNDLE_FOLDER);
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join(REPOSITORY_ENVS);
    let envs = bundle.join("envs");
    std::fs::create_dir_all(envs.join("cpu")).unwrap();
    std::fs::copy(repository.join("environments.json"), envs.join("environments.json")).unwrap();
    for file in ["pyproject.toml", "uv.lock"] {
        std::fs::copy(repository.join("cpu").join(file), envs.join("cpu").join(file)).unwrap();
    }
    std::fs::create_dir_all(bundle.join("uv-bin")).unwrap();
    write_tool(&bundle.join("uv-bin/uv"), &fake_uv_script(&bundle));
    write_tool(
        &bundle.join("fake-python"),
        &format!("#!/bin/sh\necho '{CHECK_LINE}'\n"),
    );
    bundle
}

fn set_uv_mode(bundle: &Path, mode: &str) {
    std::fs::write(bundle.join("uv-mode"), mode).unwrap();
}

/// The stand-in uv. `exec sleep` keeps its process id, so the process the stall leaves is the one the node recorded.
fn fake_uv_script(bundle: &Path) -> String {
    let record = bundle.display();
    format!(
        r#"#!/bin/sh
record='{record}'
mkdir -p "$UV_PROJECT_ENVIRONMENT/bin"
if [ "$(cat "$record/uv-mode")" = stall ]; then
  echo partial > "$UV_PROJECT_ENVIRONMENT/partial-wheel"
  echo $$ > "$record/uv-pid.txt"
  echo "Downloading torch (870.1MiB)" >&2
  exec sleep 600
fi
cp "$record/fake-python" "$UV_PROJECT_ENVIRONMENT/bin/python"
echo "Installed 1 package in 1ms" >&2
"#
    )
}

fn write_tool(path: &Path, script: &str) {
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(EXECUTABLE_MODE)).unwrap();
}
