//! `rastai doctor` end to end through the CLI against the real daemon, on the cpu environment (change entry M2-20,
//! "The L1 tests", (1); contracts 6.7, 4.4): the CLI starts the daemon, the embedded node runs the real worker's
//! self-test, the CLI follows the job to its end and prints the verdicts, and `system.hardware` then shows
//! `self_test_unix_ms` set. This box has no GPU, so the node picks `cpu` and the job is the worker's CPU smoke check:
//! the verdict list is the "no GPU" line (the fake daemon's test, tests/doctor_follow.rs, covers the GPU lines).
//!
//! It needs the cpu environment's Python (`just env-cpu`), so it is `#[ignore]`d and `just test-daemon-jobs` runs
//! it. Linux only, like the daemon guard.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use rastai_core::paths::{DataPaths, environments_dir};
use serde_json::Value;

use common::{DaemonGuard, run_rastai, test_home};

/// The cpu environment's interpreter, linked as a developer-named folder of `<data>/envs/` (as
/// tests/rebuild_index.rs does).
const CPU_PYTHON: &str = ".dev/envs/cpu/bin/python";
const ENVIRONMENT_FOLDER: &str = "cpu-dev";
const EXECUTABLE_MODE: u32 = 0o755;
const CONNECTED_STATE: &str = "connected";
const CONNECT_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(200);
/// doctor_follow.rs's line for a node with no GPU.
const NO_GPU_LINE: &str = "no GPU on this node: only the CPU environment was checked";

fn home_paths(home: &Path) -> DataPaths {
    DataPaths {
        config: home.join("config"),
        data: home.join("data"),
        cache: home.join("cache"),
        state: home.join("state"),
        runtime: home.join("runtime"),
    }
}

fn link_cpu_environment(paths: &DataPaths) {
    let python = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(CPU_PYTHON);
    assert!(python.exists(), "{} is missing: run `just env-cpu`", python.display());
    let bin = environments_dir(paths).join(ENVIRONMENT_FOLDER).join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("python");
    std::fs::write(&launcher, format!("#!/bin/sh\nexec '{}' \"$@\"\n", python.display())).unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(EXECUTABLE_MODE)).unwrap();
}

/// Starts the daemon (any verb does) and waits until its embedded node is connected, so `system.doctor` can ask it
/// for its hardware.
fn start_daemon_with_its_node(home: &Path) {
    let started = Instant::now();
    loop {
        let result = run_rastai(home, &["node", "list", "--json"]);
        let answer: Value = serde_json::from_str(result.stdout.lines().next().unwrap_or_default()).unwrap_or_default();
        let connected = answer["nodes"]
            .as_array()
            .is_some_and(|nodes| nodes.iter().any(|node| node["state"] == CONNECTED_STATE));
        if connected {
            return;
        }
        assert!(
            started.elapsed() < CONNECT_LIMIT,
            "the embedded node never connected: {result:?}"
        );
        std::thread::sleep(POLL);
    }
}

#[test]
#[ignore = "needs the cpu environment (just env-cpu); just test-daemon-jobs runs it"]
fn rastai_doctor_runs_the_self_test_and_system_hardware_then_shows_it() {
    let home = test_home("doctor-real");
    let _daemon = DaemonGuard { home: home.clone() };
    link_cpu_environment(&home_paths(&home));
    start_daemon_with_its_node(&home);

    let result = run_rastai(&home, &["doctor"]);
    assert_eq!(result.exit_code, 0, "{result:?}");
    let lines: Vec<&str> = result.stdout.lines().collect();
    let job_id = lines[0];
    assert!(job_id.starts_with("job_"), "{result:?}");
    assert!(lines.contains(&format!("{job_id} succeeded").as_str()), "{result:?}");
    assert_eq!(lines.last().copied(), Some(NO_GPU_LINE), "{result:?}");

    let hardware = run_rastai(&home, &["system", "hardware", "--json"]);
    assert_eq!(hardware.exit_code, 0, "{hardware:?}");
    let answer: Value = serde_json::from_str(hardware.stdout.lines().next().unwrap()).unwrap();
    let tested_at: i64 = answer["hardware"]["self_test_unix_ms"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(tested_at > 0, "{answer}");
}
