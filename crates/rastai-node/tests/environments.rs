//! uv environments over `EnsureEnvironment` (layout rust-node-gateway-proto.md 7.6; platform flow 1.3; contracts 4.4),
//! with a stand-in uv: a shell script that records its arguments and environment, prints uv's kind of lines, writes
//! the environment's `bin/python` (itself a stand-in that prints a check line), and can be told to stall, fail or
//! go slowly. Nothing is downloaded and no real uv runs.
//!
//! - **The pick table** on the recorded machines: the RTX 5080 box is `cuda13`; the Ryzen iGPU (gfx1036) is `cpu`
//!   with the reason, `rocm` is refused there, and uv never sees `HSA_OVERRIDE_GFX_VERSION` even when the node has it.
//! - **A sync**: progress from `resolving` to `ready`, the info last, uv's exact argument list and variables, the
//!   marker written after the check, and the marker reused with no second uv.
//! - **kill -9 of the node mid-sync** (kill -9 row 5): the node runs as a process of its own, as in reattach.rs; after
//!   the kill there is no marker, and the next ensure stops the uv left running, deletes the folder and syncs again.
//! - **Disk below the plan** is `RRS-S3001` before uv runs at all.
//! - **Failures**: a failed check keeps the folder without a marker (`RRS-H2003`); a hash mismatch deletes it
//!   (`RRS-H2005`); a uv with another hash is never run (`RRS-H2001`); a lock that isn't the node's, a plugin
//!   environment and an unknown id are refused before anything is written.
//! - **Two ensures at once** run one sync; **a dropped stream** kills uv.
//!
//! Unix only: the stand-ins are shell scripts and the node serves a Unix socket.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{
    NvidiaSmi, TestFolder, machine_from_fixture, new_test_folder, start_node, test_node_options, test_paths, write_tool,
};
use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::paths::{environment_dir, environment_sync_record_path, node_socket_path};
use rastai_formats::hashing::hash_bytes;
use rastai_node::environments::{EnvironmentOptions, READY_MARKER_FILE};
use rastai_node::jobs::signals::{is_running_process, read_process_identity};
use rastai_node::jobs::supervisor::JobEnvironment;
use rastai_node::node::{NodeOptions, run_node};
use rastai_proto::node::v1::ensure_environment_event::Payload;
use rastai_proto::node::v1::node_service_client::NodeServiceClient;
use rastai_proto::node::v1::{
    EnsureEnvironmentRequest, EnvironmentInfo, EnvironmentProgress, GetHardwareRequest, JobKind, JobSpec,
};
use rastai_transport::grpc_channel::connect_grpc_channel;
use rastai_transport::http_client::sha256_digest;
use tonic::transport::Channel;

const TEST_FOLDER_PREFIX: &str = "rnenv";
const NO_GPU: &str = "no_gpu";
const GFX1036: &str = "gfx1036_igpu";
const RTX5080: &str = "rtx5080";
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
const HOUR_SECONDS: u64 = 3600;
/// The repository's bundle files, relative to this crate.
const REPOSITORY_ENVS: &str = "../../python/envs";
/// The variable that makes this binary a node process for the process tests, naming its test folder (contracts 15.9,
/// tests only), and the one test such a process runs.
const NODE_FOLDER_VARIABLE: &str = "RASTAI_TEST_NODE_FOLDER";
const NODE_PROCESS_TEST: &str = "node_process_for_environment_tests";
const GFX_OVERRIDE: &str = "HSA_OVERRIDE_GFX_VERSION";
/// A user's own uv setting, which must not reach the node's uv either.
const USER_UV_SETTING: &str = "UV_INDEX_URL";
/// What a waiting ensure is told (environments.rs).
const WAITING_MESSAGE: &str = "waiting for another ensure of this environment";
/// What the stand-in check prints by default: a CPU torch.
const GOOD_CHECK_LINE: &str = r#"{"format_version": 1, "python_version": "3.12.3", "torch_version": "2.14.1+cpu", "backend": "cpu", "backend_version": "", "visible_devices": []}"#;

// ---- The files of a test folder ----

/// How the stand-in uv behaves, read from `uv-mode` each time it runs.
#[derive(Debug, Clone, Copy)]
enum UvMode {
    Succeed,
    /// Writes part of the environment, prints a download line, then sleeps as the same process.
    Stall,
    /// Like Succeed, a second later, so a second call can arrive meanwhile.
    Slow,
    HashMismatch,
    /// uv's error for a lock with no wheel for this platform (RRS-H2002).
    WrongPlatform,
    /// uv's error for a full disk (RRS-S3002).
    DiskFull,
    /// Like Stall, with a background child of its own (uv's grandchild of the node) that must die with the group.
    StallWithChild,
    /// Prints far more lines than a pipe, a channel and a stream window hold, then succeeds.
    Chatty,
}

fn mode_word(mode: UvMode) -> &'static str {
    match mode {
        UvMode::Succeed => "succeed",
        UvMode::Stall => "stall",
        UvMode::Slow => "slow",
        UvMode::HashMismatch => "hash-mismatch",
        UvMode::WrongPlatform => "wrong-platform",
        UvMode::DiskFull => "disk-full",
        UvMode::StallWithChild => "stall-with-child",
        UvMode::Chatty => "chatty",
    }
}

fn set_uv_mode(folder: &Path, mode: UvMode) {
    fs::write(folder.join("uv-mode"), mode_word(mode)).unwrap();
}

fn set_check(folder: &Path, line: &str, exit_code: i32) {
    fs::write(folder.join("check-output"), format!("{line}\n")).unwrap();
    fs::write(folder.join("check-exit"), exit_code.to_string()).unwrap();
}

/// The stand-in uv. `exec sleep` keeps its process id, so the process a stall leaves is the one the node recorded.
fn fake_uv_script(folder: &Path) -> String {
    let folder = folder.display();
    format!(
        r#"#!/bin/sh
record='{folder}'
echo "$*" >> "$record/uv-calls.txt"
env > "$record/uv-env.txt"
echo $$ > "$record/uv-pid.txt"
pwd > "$record/uv-cwd.txt"
mode=$(cat "$record/uv-mode")
echo "Using CPython 3.12.3 interpreter at: /usr/bin/python3.12" >&2
echo "Creating virtual environment at: $UV_PROJECT_ENVIRONMENT" >&2
mkdir -p "$UV_PROJECT_ENVIRONMENT/bin"
echo "Resolved 53 packages in 3ms" >&2
case "$mode" in
  stall)
    echo partial > "$UV_PROJECT_ENVIRONMENT/partial-wheel"
    echo "Downloading torch (870.1MiB)" >&2
    exec sleep 600 ;;
  stall-with-child)
    echo partial > "$UV_PROJECT_ENVIRONMENT/partial-wheel"
    sleep 600 &
    echo $! > "$record/uv-child-pid.txt"
    echo "Downloading torch (870.1MiB)" >&2
    exec sleep 600 ;;
  hash-mismatch)
    echo 'error: Hash mismatch for `torch==2.14.1+cpu`' >&2
    exit 2 ;;
  wrong-platform)
    echo 'error: Distribution `torch==2.14.1+cpu @ registry+https://download.pytorch.org/whl/cpu` can'"'"'t be installed because it doesn'"'"'t have a source distribution or wheel for the current platform' >&2
    exit 1 ;;
  disk-full)
    echo partial > "$UV_PROJECT_ENVIRONMENT/partial-wheel"
    echo "error: Failed to install: torch-2.14.1+cpu-cp312-cp312-linux_x86_64.whl (torch==2.14.1+cpu)" >&2
    echo "  Caused by: failed to write to file: No space left on device (os error 28)" >&2
    exit 2 ;;
  chatty)
    yes "Downloading part (1.0MiB)" | head -n 200000 >&2 ;;
  slow)
    sleep 1 ;;
esac
printf '\033[1mDownloading\033[0m torch (870.1MiB)\n' >&2
echo " Downloaded torch" >&2
echo "Prepared 53 packages in 33.1s" >&2
cp "$record/fake-python" "$UV_PROJECT_ENVIRONMENT/bin/python"
echo "Installed 53 packages in 1.2s" >&2
echo " + torch==2.14.1+cpu" >&2
touch "$record/uv-done"
"#
    )
}

/// The stand-in interpreter uv "installs": it records how it was run and whether the marker was there yet, then prints
/// the check line the test chose.
fn fake_python_script(folder: &Path) -> String {
    let folder = folder.display();
    format!(
        r#"#!/bin/sh
record='{folder}'
echo "$*" >> "$record/check-calls.txt"
echo "$0 $*" >> "$record/python-runs.txt"
pwd > "$record/check-cwd.txt"
if [ -e "$record/check-sleeps" ]; then echo $$ > "$record/check-pid.txt"; exec sleep 600; fi
if [ -e "$(dirname "$0")/../{READY_MARKER_FILE}" ]; then echo present >> "$record/marker-at-check.txt"; else echo absent >> "$record/marker-at-check.txt"; fi
cat "$record/check-output"
exit "$(cat "$record/check-exit")"
"#
    )
}

/// A test folder with the bundle (the repository's environments.json and cpu project), the stand-in uv in `uv-bin/`
/// and the stand-in interpreter, a uv that succeeds and a check that passes. Returns the stand-in uv's SHA-256.
fn prepare_folder(folder: &Path) -> String {
    let envs = folder.join("bundle/envs");
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join(REPOSITORY_ENVS);
    fs::create_dir_all(envs.join("cpu")).unwrap();
    fs::copy(repository.join("environments.json"), envs.join("environments.json")).unwrap();
    for file in ["pyproject.toml", "uv.lock"] {
        fs::copy(repository.join("cpu").join(file), envs.join("cpu").join(file)).unwrap();
    }
    fs::create_dir_all(folder.join("uv-bin")).unwrap();
    let uv_script = fake_uv_script(folder);
    write_tool(&folder.join("uv-bin/uv"), &uv_script);
    write_tool(&folder.join("fake-python"), &fake_python_script(folder));
    set_uv_mode(folder, UvMode::Succeed);
    set_check(folder, GOOD_CHECK_LINE, 0);
    sha256_digest(uv_script.as_bytes())
}

fn environment_options(folder: &Path, uv_folders: Vec<PathBuf>, uv_sha256: &str) -> EnvironmentOptions {
    EnvironmentOptions {
        projects_folder: folder.join("bundle/envs"),
        uv_folders,
        uv_sha256: uv_sha256.to_string(),
        check_timeout: CHECK_TIMEOUT,
    }
}

fn cpu_lock_hash() -> String {
    let lock = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(REPOSITORY_ENVS)
        .join("cpu/uv.lock");
    hash_bytes(&fs::read(lock).unwrap())
}

fn cpu_folder(folder: &Path) -> PathBuf {
    let hash = cpu_lock_hash();
    environment_dir(&test_paths(folder), "cpu", &hash["blake3:".len().."blake3:".len() + 12])
}

fn uv_calls(folder: &Path) -> Vec<String> {
    let text = fs::read_to_string(folder.join("uv-calls.txt")).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

fn uv_environment(folder: &Path) -> Vec<(String, String)> {
    let text = fs::read_to_string(folder.join("uv-env.txt")).unwrap();
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn uv_variable(folder: &Path, name: &str) -> Option<String> {
    let environment = uv_environment(folder);
    environment
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn uv_pid(folder: &Path) -> u32 {
    read_pid(&folder.join("uv-pid.txt"))
}

fn read_pid(path: &Path) -> u32 {
    fs::read_to_string(path).unwrap().trim().parse().unwrap()
}

/// Whether `pid` still runs (an exited process nobody reaped yet doesn't).
fn is_alive(pid: u32) -> bool {
    read_process_identity(pid).is_some_and(|identity| is_running_process(&identity))
}

async fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < WAIT_LIMIT, "waited {WAIT_LIMIT:?} for {what}");
        tokio::time::sleep(POLL).await;
    }
}

// ---- Talking to the node ----

/// Every item of one EnsureEnvironment stream: the progress, then the info if it ended with one.
#[derive(Debug, Default)]
struct EnsureOutcome {
    progress: Vec<EnvironmentProgress>,
    info: Option<EnvironmentInfo>,
}

impl EnsureOutcome {
    fn states(&self) -> Vec<&str> {
        self.progress.iter().map(|item| item.state.as_str()).collect()
    }

    /// The code of the failure, the last item, or None when the stream ended with the info.
    fn failure_code(&self) -> Option<String> {
        if self.info.is_some() {
            return None;
        }
        let last = self.progress.last()?;
        last.diagnostic.as_ref().map(|diagnostic| diagnostic.code.clone())
    }

    fn failure(&self) -> &EnvironmentProgress {
        self.progress.last().unwrap()
    }
}

fn cpu_request() -> EnsureEnvironmentRequest {
    EnsureEnvironmentRequest {
        environment_id: "cpu".to_string(),
        ..EnsureEnvironmentRequest::default()
    }
}

async fn ensure(client: &mut NodeServiceClient<Channel>, request: EnsureEnvironmentRequest) -> EnsureOutcome {
    let mut stream = client.ensure_environment(request).await.unwrap().into_inner();
    let mut outcome = EnsureOutcome::default();
    while let Some(event) = stream.message().await.unwrap() {
        assert!(outcome.info.is_none(), "an item came after the info: {event:?}");
        match event.payload.unwrap() {
            Payload::Progress(progress) => outcome.progress.push(progress),
            Payload::Info(info) => outcome.info = Some(info),
        }
    }
    outcome
}

/// A node on its own task in `folder`, on the recorded machine `fixture`, with uv found in `uv-bin/`.
struct TestNode {
    folder: TestFolder,
    client: NodeServiceClient<Channel>,
    node: tokio::task::JoinHandle<Result<(), rastai_node::error::NodeError>>,
}

impl Drop for TestNode {
    fn drop(&mut self) {
        self.node.abort();
    }
}

fn node_options(folder: &Path, fixture: &str, uv_folders: Vec<PathBuf>, uv_sha256: &str) -> NodeOptions {
    let sources = machine_from_fixture(fixture, folder, NvidiaSmi::Recorded, TOOL_TIMEOUT);
    let mut options = test_node_options(folder, sources);
    options.settings.free_space_margin_bytes = 0;
    options.settings.heartbeat_seconds = HOUR_SECONDS;
    options.jobs.uv_environments = environment_options(folder, uv_folders, uv_sha256);
    options
}

/// A node on `fixture` in a new test folder; `change` adjusts its options, given the folder.
async fn start_test_node_with(fixture: &str, change: impl FnOnce(&mut NodeOptions, &Path)) -> TestNode {
    let folder = new_test_folder(TEST_FOLDER_PREFIX);
    let uv_sha256 = prepare_folder(&folder.path);
    let mut options = node_options(&folder.path, fixture, vec![folder.path.join("uv-bin")], &uv_sha256);
    change(&mut options, &folder.path);
    let (node, client) = start_node(options).await;
    TestNode { folder, client, node }
}

async fn start_test_node(fixture: &str) -> TestNode {
    start_test_node_with(fixture, |_, _| {}).await
}

// ---- The pick table ----

// The recorded RTX 5080 (sm_120, driver 595) picks cuda13, and the iGPU-only box (gfx1036) picks cpu: the node's
// GetHardware says so in `backend`. On the iGPU box rocm is refused before anything runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_recorded_machines_pick_their_environments_and_rocm_is_never_forced() {
    let mut rtx = start_test_node(RTX5080).await;
    let hardware = rtx
        .client
        .get_hardware(GetHardwareRequest {})
        .await
        .unwrap()
        .into_inner();
    assert_eq!(hardware.hardware.unwrap().backend, "cuda13");

    let mut igpu = start_test_node(GFX1036).await;
    let hardware = igpu
        .client
        .get_hardware(GetHardwareRequest {})
        .await
        .unwrap()
        .into_inner();
    assert_eq!(hardware.hardware.unwrap().backend, "cpu");
    let rocm = EnsureEnvironmentRequest {
        environment_id: "rocm".to_string(),
        ..EnsureEnvironmentRequest::default()
    };
    let refused = ensure(&mut igpu.client, rocm).await;
    assert_eq!(refused.failure_code().as_deref(), Some("RRS-N0004"));
    assert!(
        refused
            .failure()
            .diagnostic
            .as_ref()
            .unwrap()
            .message
            .contains("environment rocm on this hardware")
    );
    assert_eq!(refused.progress.len(), 1);
    assert!(uv_calls(&igpu.folder.path).is_empty());
}

// ---- A sync ----

// The whole path: progress from resolving to ready with the expected download first, the info last, uv run with
// exactly its argument list and layout 7.6's variables, the check run with -I after the sync, the marker written after
// the check, and on the next ensure the marker reused without uv.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sync_streams_progress_writes_the_marker_after_the_check_and_is_reused() {
    let mut node = start_test_node(NO_GPU).await;
    let folder = node.folder.path.clone();
    let outcome = ensure(&mut node.client, cpu_request()).await;

    let info = outcome.info.clone().unwrap_or_else(|| panic!("no info: {outcome:?}"));
    assert_eq!(outcome.states().first(), Some(&"resolving"));
    assert!(
        outcome.progress[0].message.starts_with("expected download 0.74 GiB"),
        "{:?}",
        outcome.progress[0]
    );
    for step in ["downloading", "installing", "verifying"] {
        assert!(outcome.states().contains(&step), "{:?}", outcome.states());
    }
    assert_eq!(outcome.states().last(), Some(&"ready"));
    let escaped = outcome
        .progress
        .iter()
        .find(|item| item.message.contains("torch (870.1MiB)"))
        .unwrap();
    assert_eq!(
        escaped.message, "Downloading torch (870.1MiB)",
        "colour codes are dropped"
    );
    assert!(info.ready);
    assert_eq!(info.environment_id, "cpu");
    assert_eq!(info.lock_hash, cpu_lock_hash());
    assert_eq!(PathBuf::from(&info.path), cpu_folder(&folder));
    assert_eq!(info.python_version, "3.12.3");
    assert_eq!(info.torch_version, "2.14.1+cpu");
    assert!(info.size_bytes > 0);

    let project = folder.join("bundle/envs/cpu");
    assert_eq!(
        uv_calls(&folder),
        [format!("sync --frozen --no-dev --project {}", project.display())]
    );
    let paths = test_paths(&folder);
    assert_layout_variables(&folder, &info.path);
    let check_calls = fs::read_to_string(folder.join("check-calls.txt")).unwrap();
    assert_eq!(check_calls.trim(), "-I -m rastai_worker check");
    assert_run_in_project(&folder, &project);
    assert_eq!(
        fs::read_to_string(folder.join("marker-at-check.txt")).unwrap().trim(),
        "absent"
    );
    let marker: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(cpu_folder(&folder).join(READY_MARKER_FILE)).unwrap()).unwrap();
    assert_eq!(marker["lock_hash"], cpu_lock_hash());
    assert_eq!(marker["format_version"], 1);
    assert!(!environment_sync_record_path(&paths, "cpu", &info.path[info.path.len() - 12..]).exists());

    let again = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(again.states(), ["ready"]);
    assert_eq!(again.info.unwrap(), info);
    assert_eq!(uv_calls(&folder).len(), 1, "a ready environment is reused without uv");
}

/// uv and the check run in the bundle's project folder, never wherever the node was started.
fn assert_run_in_project(folder: &Path, project: &Path) {
    let project_text = project.display().to_string();
    for name in ["uv-cwd.txt", "check-cwd.txt"] {
        assert_eq!(fs::read_to_string(folder.join(name)).unwrap().trim(), project_text);
    }
}

/// Layout 7.6's variables, as the stand-in uv saw them.
fn assert_layout_variables(folder: &Path, environment_path: &str) {
    let paths = test_paths(folder);
    let cache = paths.cache.join("uv").display().to_string();
    let python_installs = paths.data.join("python").display().to_string();
    assert_eq!(
        uv_variable(folder, "UV_PROJECT_ENVIRONMENT").as_deref(),
        Some(environment_path)
    );
    assert_eq!(uv_variable(folder, "UV_CACHE_DIR"), Some(cache));
    assert_eq!(uv_variable(folder, "UV_PYTHON").as_deref(), Some("3.12"));
    assert_eq!(
        uv_variable(folder, "UV_PYTHON_PREFERENCE").as_deref(),
        Some("only-managed")
    );
    assert_eq!(uv_variable(folder, "UV_PYTHON_INSTALL_DIR"), Some(python_installs));
    assert_eq!(uv_variable(folder, "UV_NO_CONFIG").as_deref(), Some("1"));
}

// An empty environment id is the node's own pick, and an empty lock hash its own lock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_request_ensures_the_picked_environment() {
    let mut node = start_test_node(NO_GPU).await;
    let outcome = ensure(&mut node.client, EnsureEnvironmentRequest::default()).await;
    let info = outcome.info.unwrap_or_else(|| panic!("{:?}", outcome.progress));
    assert_eq!(info.environment_id, "cpu");
    let with_lock = EnsureEnvironmentRequest {
        lock_hash: cpu_lock_hash(),
        ..cpu_request()
    };
    assert!(ensure(&mut node.client, with_lock).await.info.is_some());
}

// Once ready, the environment is one jobs run in: before the ensure a job in cpu is refused for want of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_in_a_ready_environment_and_not_before() {
    let mut node = start_test_node(NO_GPU).await;
    let before = node.client.start_job(job_spec()).await.unwrap().into_inner();
    assert_eq!(before.last_error.unwrap().code, "RRS-N0004");
    assert!(ensure(&mut node.client, cpu_request()).await.info.is_some());
    let after = node.client.start_job(job_spec()).await.unwrap().into_inner();
    let refusal = after.last_error.as_ref().map(|diagnostic| diagnostic.code.clone());
    assert_ne!(refusal.as_deref(), Some("RRS-N0004"), "{after:?}");
    let calls = || fs::read_to_string(node.folder.path.join("check-calls.txt")).unwrap_or_default();
    wait_until("the worker to start in the environment", || {
        calls().contains("rastai_worker run")
    })
    .await;
}

// A folder a failed sync left is never a job's environment, even when a named environment points at it (the daemon
// lists every folder of `<data>/envs/` for its embedded node): only the marker makes it one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_never_runs_in_a_folder_without_a_marker() {
    let mut node = start_test_node_with(NO_GPU, |options, folder| {
        options.jobs.environments = vec![JobEnvironment {
            environment_id: "cpu".to_string(),
            folder: cpu_folder(folder),
        }];
    })
    .await;
    let folder = node.folder.path.clone();
    set_check(&folder, r#"{"format_version": 1, "error": "ImportError: no torch"}"#, 1);
    let failed = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(failed.failure_code().as_deref(), Some("RRS-H2003"));
    assert!(cpu_folder(&folder).join("bin/python").exists());
    let refused = node.client.start_job(job_spec()).await.unwrap().into_inner();
    assert_eq!(refused.last_error.unwrap().code, "RRS-N0004");

    set_check(&folder, GOOD_CHECK_LINE, 0);
    assert!(ensure(&mut node.client, cpu_request()).await.info.is_some());
    let started = node.client.start_job(job_spec()).await.unwrap().into_inner();
    let refusal = started.last_error.as_ref().map(|diagnostic| diagnostic.code.clone());
    assert_ne!(refusal.as_deref(), Some("RRS-N0004"), "{started:?}");
}

// B2 (review round 1), changed by M2-19 part B (contracts 4.4, "Which folder runs an id's jobs"): a named folder shaped
// like a uv folder, `cpu-<12 hex>`, without its own marker (one a sync of an older bundle left, say) is no environment:
// the job is refused and its interpreter never runs. With its own complete marker of that older lock it still isn't
// one (M2-16 let it run; M2-19 doesn't): it holds an older bundle's packages.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_uv_named_folder_without_its_marker_never_runs_a_job() {
    let mut node = start_test_node_with(NO_GPU, |options, folder| {
        let named = test_paths(folder).data.join("envs/cpu-aaaaaaaaaaaa");
        fs::create_dir_all(named.join("bin")).unwrap();
        fs::copy(folder.join("fake-python"), named.join("bin/python")).unwrap();
        options.jobs.environments = vec![JobEnvironment {
            environment_id: "cpu".to_string(),
            folder: named,
        }];
    })
    .await;
    let folder = node.folder.path.clone();
    let named = test_paths(&folder).data.join("envs/cpu-aaaaaaaaaaaa");
    let refused = node.client.start_job(job_spec()).await.unwrap().into_inner();
    assert_eq!(refused.last_error.unwrap().code, "RRS-N0004");
    let calls = || fs::read_to_string(folder.join("check-calls.txt")).unwrap_or_default();
    assert!(!calls().contains("rastai_worker run"));

    let marker = format!(
        r#"{{"format_version": 1, "lock_hash": "blake3:aaaaaaaaaaaa{}", "python_version": "3.12.3", "torch_version": "2.14.1+cpu", "backend": "cpu"}}"#,
        "0".repeat(52)
    );
    fs::write(named.join(READY_MARKER_FILE), marker).unwrap();
    let still_refused = node.client.start_job(job_spec()).await.unwrap().into_inner();
    assert_eq!(still_refused.last_error.unwrap().code, "RRS-N0004");
    assert!(
        !calls().contains("rastai_worker run"),
        "an older lock's folder ran a job"
    );
    let listed = environments(&mut node.client).await;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(!listed[0].ready, "the older lock's folder is never listed: {listed:?}");
    assert_eq!(listed[0].lock_hash, cpu_lock_hash());
}

async fn environments(client: &mut NodeServiceClient<Channel>) -> Vec<EnvironmentInfo> {
    let response = client.get_hardware(GetHardwareRequest {}).await.unwrap().into_inner();
    response.environments
}

fn named_folder(folder: &Path, name: &str) -> PathBuf {
    let named = test_paths(folder).data.join("envs").join(name);
    fs::create_dir_all(named.join("bin")).unwrap();
    fs::copy(folder.join("fake-python"), named.join("bin/python")).unwrap();
    named
}

// ---- GetHardware's environments (M2-19 part B; contracts 4.4) ----

// A fresh node lists the one environment its hardware can use, not ready, with the bundle's lock and the expected
// download environments.json gives (the figure its own disk check uses). After the install it is the ready uv folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_hardware_lists_each_usable_environment_ready_or_not() {
    // The bundle ships cuda13 too (review round 1, M20): a CPU box doesn't list it.
    let mut node = start_test_node_with(NO_GPU, |_, folder| add_bundle_project(folder, "cuda13")).await;
    let before = environments(&mut node.client).await;
    let expected_download = (0.74_f64 * 1024.0 * 1024.0 * 1024.0).ceil() as u64;
    assert_eq!(
        before,
        [EnvironmentInfo {
            environment_id: "cpu".to_string(),
            lock_hash: cpu_lock_hash(),
            ready: false,
            expected_download_bytes: expected_download,
            ..EnvironmentInfo::default()
        }]
    );
    let info = ensure(&mut node.client, cpu_request()).await.info.unwrap();
    let after = environments(&mut node.client).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0], info);
    assert_eq!(PathBuf::from(&after[0].path), cpu_folder(&node.folder.path));
    assert_eq!(after[0].expected_download_bytes, expected_download);
}

// The recorded RTX 5080 box can use cuda13, so it lists it beside cpu, not ready; cuda126 isn't in this bundle.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gpu_box_lists_its_gpu_environment_beside_cpu() {
    let mut node = start_test_node_with(RTX5080, |_, folder| add_bundle_project(folder, "cuda13")).await;
    let listed = environments(&mut node.client).await;
    let ids: Vec<(&str, bool)> = listed
        .iter()
        .map(|info| (info.environment_id.as_str(), info.ready))
        .collect();
    assert_eq!(ids, [("cpu", false), ("cuda13", false)], "{listed:?}");
    let expected_cuda13 = (5.15_f64 * 1024.0 * 1024.0 * 1024.0).ceil() as u64;
    assert_eq!(listed[1].expected_download_bytes, expected_cuda13);
}

/// Copies one more of the repository's environment projects into the test bundle.
fn add_bundle_project(folder: &Path, environment_id: &str) {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(REPOSITORY_ENVS)
        .join(environment_id);
    let project = folder.join("bundle/envs").join(environment_id);
    fs::create_dir_all(&project).unwrap();
    for file in ["pyproject.toml", "uv.lock"] {
        fs::copy(repository.join(file), project.join(file)).unwrap();
    }
}

// A developer's `cpu-dev` serves cpu until the bundle's uv folder is ready, then the uv folder does (for listing and
// for jobs alike); a named folder of an id the bundle doesn't ship is listed after the bundle's, ready.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_developer_folder_serves_its_id_until_the_uv_folder_is_ready() {
    let mut node = start_test_node_with(NO_GPU, |options, folder| {
        let named = |id: &str, name: &str| JobEnvironment {
            environment_id: id.to_string(),
            folder: named_folder(folder, name),
        };
        options.jobs.environments = vec![named("zz", "zz-dev"), named("cpu", "cpu-dev"), named("cpu", "cpu-alt")];
    })
    .await;
    let folder = node.folder.path.clone();
    let envs = test_paths(&folder).data.join("envs");
    let listed = environments(&mut node.client).await;
    let ids: Vec<&str> = listed.iter().map(|info| info.environment_id.as_str()).collect();
    assert_eq!(ids, ["cpu", "zz"], "{listed:?}");
    assert!(
        listed.iter().all(|info| info.ready && info.lock_hash.is_empty()),
        "{listed:?}"
    );
    assert_eq!(PathBuf::from(&listed[0].path), envs.join("cpu-alt"), "first by name");
    assert_eq!(PathBuf::from(&listed[1].path), envs.join("zz-dev"));

    // Review round 1 (B1): a job runs where the listing says, the first developer folder by name...
    let job_runs = || worker_interpreters(&folder);
    let before = node.client.start_job(job_spec()).await.unwrap().into_inner();
    assert!(before.last_error.is_none(), "{before:?}");
    wait_until("the job to start in cpu-alt", || job_runs().len() == 1).await;
    assert_eq!(job_runs(), [envs.join("cpu-alt/bin/python")]);

    let info = ensure(&mut node.client, cpu_request()).await.info.unwrap();
    let listed = environments(&mut node.client).await;
    assert_eq!(listed[0], info, "the ready uv folder wins");
    assert_eq!(listed[1].environment_id, "zz");
    // ...and once the uv folder of the current lock is ready, there, though cpu-alt and cpu-dev still exist.
    let after = node.client.start_job(job_spec()).await.unwrap().into_inner();
    assert!(after.last_error.is_none(), "{after:?}");
    wait_until("the job to start in the uv folder", || job_runs().len() == 2).await;
    assert_eq!(job_runs()[1], cpu_folder(&folder).join("bin/python"));
}

/// The interpreter of each worker the node started (`-m rastai_worker run`), in order, from the stand-in's record.
fn worker_interpreters(folder: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(folder.join("python-runs.txt")).unwrap_or_default();
    text.lines()
        .filter(|line| line.contains("rastai_worker run"))
        .filter_map(|line| line.split_whitespace().next())
        .map(PathBuf::from)
        .collect()
}

// A sync killed or failed before its marker leaves a uv folder that is never listed: the id stays `ready` false, so
// the First Run offers the install again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_sync_leaves_its_environment_not_ready() {
    let mut node = start_test_node(NO_GPU).await;
    let folder = node.folder.path.clone();
    set_check(&folder, r#"{"format_version": 1, "error": "ImportError: no torch"}"#, 1);
    let failed = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(failed.failure_code().as_deref(), Some("RRS-H2003"));
    assert!(cpu_folder(&folder).exists(), "the check's failure keeps the folder");
    let listed = environments(&mut node.client).await;
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].ready);
    assert!(listed[0].path.is_empty());
}

fn job_spec() -> JobSpec {
    JobSpec {
        job_id: new_id(IdPrefix::Job).unwrap(),
        run_id: new_id(IdPrefix::Run).unwrap(),
        kind: JobKind::Train as i32,
        environment_id: "cpu".to_string(),
        ..JobSpec::default()
    }
}

// ---- The disk check ----

// Disk below the plan: RRS-S3001 is the stream's only item, uv never ran and no folder exists.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disk_below_the_plan_is_rrs_s3001_before_uv_runs() {
    let mut node = start_test_node_with(NO_GPU, |options, _| {
        options.settings.free_space_margin_bytes = u64::MAX / 2;
    })
    .await;
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-S3001"));
    assert_eq!(outcome.progress.len(), 1, "{:?}", outcome.progress);
    assert!(
        uv_calls(&node.folder.path).is_empty(),
        "uv ran: {:?}",
        uv_calls(&node.folder.path)
    );
    assert!(!cpu_folder(&node.folder.path).exists());
}

// ---- Failures ----

// A failed check (here: a GPU-less torch in a check that says so) is RRS-H2003 at the verifying step with the check's
// reason; the folder stays for the bundle and has no marker, and the next ensure syncs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_check_keeps_the_folder_without_a_marker_and_the_next_ensure_syncs_again() {
    let mut node = start_test_node(NO_GPU).await;
    let folder = node.folder.path.clone();
    set_check(
        &folder,
        r#"{"format_version": 1, "error": "ImportError: libtorch_cpu.so: cannot open"}"#,
        1,
    );
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-H2003"));
    assert_eq!(outcome.failure().state, "verifying");
    let message = &outcome.failure().diagnostic.as_ref().unwrap().message;
    assert!(
        message.contains("ImportError: libtorch_cpu.so: cannot open"),
        "{message}"
    );
    assert!(cpu_folder(&folder).join("bin/python").exists());
    assert!(!cpu_folder(&folder).join(READY_MARKER_FILE).exists());

    set_check(&folder, "not a check line", 0);
    let unreadable = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(unreadable.failure_code().as_deref(), Some("RRS-H2003"));
    assert!(!cpu_folder(&folder).join(READY_MARKER_FILE).exists());

    set_check(&folder, GOOD_CHECK_LINE, 0);
    assert!(ensure(&mut node.client, cpu_request()).await.info.is_some());
    assert_eq!(uv_calls(&folder).len(), 3, "each ensure without a marker syncs again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hash_mismatch_is_rrs_h2005_and_deletes_the_folder() {
    let mut node = start_test_node(NO_GPU).await;
    set_uv_mode(&node.folder.path, UvMode::HashMismatch);
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-H2005"));
    assert!(
        outcome
            .failure()
            .diagnostic
            .as_ref()
            .unwrap()
            .message
            .contains("torch==2.14.1+cpu")
    );
    assert_eq!(outcome.failure().state, "resolving");
    assert!(!cpu_folder(&node.folder.path).exists());
}

// uv's platform error is RRS-H2002 naming the platform, at the step uv was in, and the folder goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lock_without_wheels_for_this_platform_is_rrs_h2002() {
    let mut node = start_test_node(NO_GPU).await;
    set_uv_mode(&node.folder.path, UvMode::WrongPlatform);
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-H2002"));
    let message = &outcome.failure().diagnostic.as_ref().unwrap().message;
    assert!(message.contains(std::env::consts::OS), "{message}");
    assert_eq!(outcome.failure().state, "resolving");
    assert!(!cpu_folder(&node.folder.path).exists());
}

// A disk that fills during the sync is RRS-S3002, and the half-written folder goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disk_that_fills_mid_sync_is_rrs_s3002_and_deletes_the_folder() {
    let mut node = start_test_node(NO_GPU).await;
    set_uv_mode(&node.folder.path, UvMode::DiskFull);
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-S3002"));
    assert!(!cpu_folder(&node.folder.path).exists());
}

// A check that doesn't finish is RRS-H2003 after the timeout, its process group is killed, and no marker is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_that_hangs_is_killed_at_its_timeout() {
    let mut node = start_test_node_with(NO_GPU, |options, _| {
        options.jobs.uv_environments.check_timeout = Duration::from_secs(1);
    })
    .await;
    let folder = node.folder.path.clone();
    fs::write(folder.join("check-sleeps"), "").unwrap();
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-H2003"));
    assert_eq!(outcome.failure().state, "verifying");
    let message = &outcome.failure().diagnostic.as_ref().unwrap().message;
    assert!(message.contains("didn't finish within 1 s"), "{message}");
    let check = read_pid(&folder.join("check-pid.txt"));
    wait_until("the hung check to be killed", || !is_alive(check)).await;
    assert!(!cpu_folder(&folder).join(READY_MARKER_FILE).exists());
}

// uv is looked for in order, and only a copy with the pinned hash runs: a bundle uv with another hash is passed over
// (never run) for the right one later on the list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_uv_with_the_pinned_hash_runs_and_no_other() {
    let mut node = start_test_node_with(NO_GPU, |options, folder| {
        let wrong = folder.join("wrong-uv-bin");
        fs::create_dir_all(&wrong).unwrap();
        let script = format!("#!/bin/sh\ntouch '{}'\nexit 0\n", folder.join("wrong-uv-ran").display());
        write_tool(&wrong.join("uv"), &script);
        options.jobs.uv_environments.uv_folders.insert(0, wrong);
    })
    .await;
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert!(outcome.info.is_some(), "{:?}", outcome.progress);
    assert!(
        !node.folder.path.join("wrong-uv-ran").exists(),
        "a uv with another hash ran"
    );
    assert_eq!(uv_calls(&node.folder.path).len(), 1);
}

// A uv whose SHA-256 isn't the pinned one is never run: RRS-H2001 naming it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_uv_with_another_hash_is_never_run() {
    let mut node = start_test_node_with(NO_GPU, |options, _| {
        options.jobs.uv_environments.uv_sha256 = "0".repeat(64);
    })
    .await;
    let outcome = ensure(&mut node.client, cpu_request()).await;
    assert_eq!(outcome.failure_code().as_deref(), Some("RRS-H2001"));
    assert!(
        outcome
            .failure()
            .diagnostic
            .as_ref()
            .unwrap()
            .message
            .contains("uv-bin/uv")
    );
    assert!(uv_calls(&node.folder.path).is_empty());
}

// Refusals before anything is written: a lock that isn't the node's, a plugin environment, an id that would be a
// path, and an environment the bundle doesn't ship.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_the_node_cannot_serve_are_refused_before_anything_is_written() {
    let mut node = start_test_node(NO_GPU).await;
    let refusals = [
        (
            EnsureEnvironmentRequest {
                lock_hash: format!("blake3:{}", "0".repeat(64)),
                ..cpu_request()
            },
            "RRS-N0004",
        ),
        (
            EnsureEnvironmentRequest {
                plugin_id: "word_count".to_string(),
                plugin_version: "1.0.0".to_string(),
                ..cpu_request()
            },
            "RRS-H0003",
        ),
        (
            EnsureEnvironmentRequest {
                environment_id: "../cpu".to_string(),
                ..EnsureEnvironmentRequest::default()
            },
            "RRS-N0004",
        ),
        (
            EnsureEnvironmentRequest {
                environment_id: "cuda13".to_string(),
                ..EnsureEnvironmentRequest::default()
            },
            "RRS-N0004",
        ),
    ];
    for (request, code) in refusals {
        let outcome = ensure(&mut node.client, request.clone()).await;
        assert_eq!(outcome.failure_code().as_deref(), Some(code), "{request:?}");
        assert_eq!(outcome.progress.len(), 1, "{request:?}");
        assert_eq!(outcome.failure().state, "");
    }
    assert!(uv_calls(&node.folder.path).is_empty());
    assert!(!test_paths(&node.folder.path).data.join("envs").exists());
}

// ---- Two callers, and a caller that leaves ----

// Two ensures at once wait on one lock: one sync, and both get the ready environment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_ensures_at_once_run_one_sync() {
    let node = start_test_node(NO_GPU).await;
    set_uv_mode(&node.folder.path, UvMode::Slow);
    let mut first_client = node.client.clone();
    let mut second_client = node.client.clone();
    let (first, second) = tokio::join!(
        ensure(&mut first_client, cpu_request()),
        ensure(&mut second_client, cpu_request())
    );
    assert_eq!(first.info.clone().unwrap(), second.info.clone().unwrap());
    assert_eq!(uv_calls(&node.folder.path).len(), 1);
    // The calls overlapped: the second found the lock held (it was told it waits) and then the marker.
    let waited = |outcome: &EnsureOutcome| {
        outcome.states() == ["resolving", "ready"] && outcome.progress[0].message == WAITING_MESSAGE
    };
    assert!(waited(&first) || waited(&second), "{first:?}\n{second:?}");
}

// A daemon that reads slowly never stalls uv: lines the stream can't take yet are dropped, uv's output keeps draining
// and uv finishes while nobody reads; the reader then gets the rest, the last step uv was in, and the info.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_reader_never_blocks_uv() {
    let mut node = start_test_node(NO_GPU).await;
    let folder = node.folder.path.clone();
    set_uv_mode(&folder, UvMode::Chatty);
    let mut stream = node
        .client
        .ensure_environment(cpu_request())
        .await
        .unwrap()
        .into_inner();
    stream.message().await.unwrap().unwrap();
    wait_until("uv to finish while nobody reads", || folder.join("uv-done").exists()).await;
    let mut states = Vec::new();
    let mut info = None;
    while let Some(event) = stream.message().await.unwrap() {
        match event.payload {
            Some(Payload::Progress(progress)) => states.push(progress.state),
            Some(Payload::Info(environment)) => info = Some(environment),
            None => {}
        }
    }
    assert!(info.is_some(), "{states:?}");
    assert!(states.len() < 200_000, "lines were dropped, not queued");
    assert!(
        states.contains(&"installing".to_string()),
        "the step uv ended in is sent"
    );
}

// A daemon that drops the stream mid-sync stops uv: its process group is killed, the sync record goes, and no marker
// is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_stream_kills_uv() {
    let mut node = start_test_node(NO_GPU).await;
    let folder = node.folder.path.clone();
    set_uv_mode(&folder, UvMode::StallWithChild);
    let mut stream = node
        .client
        .ensure_environment(cpu_request())
        .await
        .unwrap()
        .into_inner();
    loop {
        let event = stream.message().await.unwrap().unwrap();
        if let Some(Payload::Progress(progress)) = event.payload
            && progress.state == "downloading"
        {
            break;
        }
    }
    let pid = uv_pid(&folder);
    let child = read_pid(&folder.join("uv-child-pid.txt"));
    assert!(is_alive(pid) && is_alive(child));
    drop(stream);
    wait_until("uv to be killed", || !is_alive(pid)).await;
    wait_until("uv's own child to be killed with its group", || !is_alive(child)).await;
    let record = environment_sync_record_path(&test_paths(&folder), "cpu", &cpu_lock_hash()[7..19]);
    wait_until("the sync record to go", || !record.exists()).await;
    assert!(!cpu_folder(&folder).join(READY_MARKER_FILE).exists());
}

// ---- The node as a process of its own ----

/// Not a test of its own: the process tests start this binary again to run only this, with `RASTAI_TEST_NODE_FOLDER`
/// naming the folder, so the node is a process they can SIGKILL or give an environment. Its uv is found on `PATH`.
/// Without the variable it returns at once.
#[test]
fn node_process_for_environment_tests() {
    let Ok(folder) = std::env::var(NODE_FOLDER_VARIABLE) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let fixture = fs::read_to_string(folder.join("fixture.txt")).unwrap();
    let uv_sha256 = fs::read_to_string(folder.join("uv-sha256.txt")).unwrap();
    let path_value = std::env::var_os("PATH").unwrap_or_default();
    let uv_folders: Vec<PathBuf> = std::env::split_paths(&path_value).collect();
    let options = node_options(&folder, fixture.trim(), uv_folders, uv_sha256.trim());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let stopped = runtime.block_on(run_node(options));
    panic!("the node stopped: {stopped:?}");
}

/// A node process and a client of its node.sock. It is SIGKILLed when dropped.
struct NodeProcess {
    process: Child,
    client: NodeServiceClient<Channel>,
}

impl Drop for NodeProcess {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl NodeProcess {
    fn kill_9(mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

/// A test folder prepared for a node process on `fixture`.
fn node_process_folder(fixture: &str) -> TestFolder {
    let folder = new_test_folder(TEST_FOLDER_PREFIX);
    let uv_sha256 = prepare_folder(&folder.path);
    fs::write(folder.path.join("fixture.txt"), fixture).unwrap();
    fs::write(folder.path.join("uv-sha256.txt"), uv_sha256).unwrap();
    folder
}

/// Starts a node process in `folder` with the stand-in uv's folder first on its `PATH` and `environment` added, and
/// returns once its node.sock answers.
async fn start_node_process(folder: &Path, environment: &[(&str, &str)]) -> NodeProcess {
    let output_path = folder.join("node-output.txt");
    let output = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&output_path)
        .unwrap();
    let mut path_value = std::ffi::OsString::from(folder.join("uv-bin"));
    path_value.push(":");
    path_value.push(std::env::var_os("PATH").unwrap_or_default());
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([NODE_PROCESS_TEST, "--exact", "--nocapture"])
        .env(NODE_FOLDER_VARIABLE, folder)
        .env("PATH", path_value)
        .stdin(Stdio::null())
        .stdout(output.try_clone().unwrap())
        .stderr(output);
    for (name, value) in environment {
        command.env(name, value);
    }
    let mut process = command.spawn().unwrap();
    let socket_path = node_socket_path(&test_paths(folder));
    let started = Instant::now();
    loop {
        if let Ok(channel) = connect_grpc_channel(&socket_path).await {
            return NodeProcess {
                process,
                client: NodeServiceClient::new(channel),
            };
        }
        let exited = process.try_wait().unwrap();
        let printed = fs::read_to_string(&output_path).unwrap_or_default();
        if exited.is_some() || started.elapsed() >= WAIT_LIMIT {
            let _ = process.kill();
            let _ = process.wait();
        }
        assert!(exited.is_none(), "the node process stopped: {exited:?}\n{printed}");
        assert!(started.elapsed() < WAIT_LIMIT, "node.sock didn't answer\n{printed}");
        tokio::time::sleep(POLL).await;
    }
}

// The gfx1036 acceptance row as the node runs it: on the iGPU box a node whose own environment holds
// HSA_OVERRIDE_GFX_VERSION (and a user's UV_INDEX_URL) picks cpu for an empty request, and uv sees neither variable.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_the_gfx1036_box_uv_never_sees_hsa_override_gfx_version() {
    let folder = node_process_folder(GFX1036);
    let environment = [
        (GFX_OVERRIDE, "11.0.0"),
        (USER_UV_SETTING, "https://elsewhere.example/simple"),
    ];
    let mut node = start_node_process(&folder.path, &environment).await;
    let outcome = ensure(&mut node.client, EnsureEnvironmentRequest::default()).await;
    let info = outcome.info.unwrap_or_else(|| panic!("{:?}", outcome.progress));
    assert_eq!(info.environment_id, "cpu");
    let names: Vec<String> = uv_environment(&folder.path).into_iter().map(|(name, _)| name).collect();
    assert!(!names.iter().any(|name| name == GFX_OVERRIDE), "{names:?}");
    assert!(!names.iter().any(|name| name == USER_UV_SETTING), "{names:?}");
    assert_eq!(uv_variable(&folder.path, "UV_NO_CONFIG").as_deref(), Some("1"));
}

// kill -9 row 5: the node dies while uv syncs. The folder is left without a marker, with the sync record and the uv
// still running. The next node's ensure kills that uv, deletes the folder (its partial file goes) and syncs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_killed_sync_leaves_no_marker_and_the_next_ensure_rebuilds() {
    let folder = node_process_folder(NO_GPU);
    let environment_folder = cpu_folder(&folder.path);
    let record = environment_sync_record_path(&test_paths(&folder.path), "cpu", &cpu_lock_hash()[7..19]);
    set_uv_mode(&folder.path, UvMode::Stall);
    let mut first_node = start_node_process(&folder.path, &[]).await;
    let mut stream = first_node
        .client
        .ensure_environment(cpu_request())
        .await
        .unwrap()
        .into_inner();
    loop {
        let event = stream.message().await.unwrap().unwrap();
        if let Some(Payload::Progress(progress)) = event.payload
            && progress.state == "downloading"
        {
            break;
        }
    }
    let leftover_uv = uv_pid(&folder.path);
    first_node.kill_9();

    assert!(environment_folder.join("partial-wheel").exists());
    assert!(!environment_folder.join(READY_MARKER_FILE).exists());
    assert!(record.exists(), "the sync record outlives the node");
    assert!(
        is_alive(leftover_uv),
        "a uv the node started outlives a kill -9 of the node"
    );

    set_uv_mode(&folder.path, UvMode::Succeed);
    let mut node = start_node_process(&folder.path, &[]).await;
    let outcome = ensure(&mut node.client, cpu_request()).await;
    let info = outcome.info.unwrap_or_else(|| panic!("{:?}", outcome.progress));
    assert!(info.ready);
    assert!(!is_alive(leftover_uv), "the leftover uv was stopped");
    assert!(
        !environment_folder.join("partial-wheel").exists(),
        "the incomplete folder was deleted"
    );
    assert!(environment_folder.join(READY_MARKER_FILE).exists());
    assert!(!record.exists());
    assert_eq!(uv_calls(&folder.path).len(), 2);
}
