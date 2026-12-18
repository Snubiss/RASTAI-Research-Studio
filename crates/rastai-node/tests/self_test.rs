//! The node's half of the `doctor_selftest` job, through a running node's NodeService over node.sock (contracts 4.4,
//! "The `doctor_selftest` job"; layout rust-node-gateway-proto.md 7.4, "A `doctor_selftest` job's next launch"; plan
//! M2-20 part C).
//!
//! The node runs the real worker (`rastai_worker`) in the cpu environment's Python, behind
//! `tests/support/self_test_worker.py`, which swaps in a CPU backend standing in for the visible GPUs and makes the
//! GPUs a test names hang or crash the process at their warm-up. So every launch, record, verdict, exit code and
//! refusal is the worker's own; only the device is a stand-in. The machine is the recorded owner's box
//! (`rtx5080_rtx3090_gfx1036`): the node picks `cuda13` and tests NVIDIA GPUs 0 and 1 (the gfx1036 iGPU is AMD 0,
//! which the pick can't use). The tests shorten the watchdog's clocks.
//!
//! Every wait is a bounded poll for a condition (the job's state, a record in the run's log), never a sleep that
//! hopes something happened. The tests need the cpu environment (`just env-cpu`), so they are `#[ignore]`d in a
//! plain `cargo test` and `just test-node-jobs` runs them. Linux only: the node reads /proc and signals groups.

#[cfg(target_os = "linux")]
mod common;

#[cfg(target_os = "linux")]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod on_linux {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use rastai_core::ids::{IdPrefix, new_id};
    use rastai_core::paths::{DataPaths, hardware_profile_path, node_socket_path, run_dir, run_events_log_path};
    use rastai_node::environments::production_environment_options;
    use rastai_node::error::NodeError;
    use rastai_node::jobs::download_job::production_download_job_options;
    use rastai_node::jobs::job_file::{job_file_path, read_job_file};
    use rastai_node::jobs::self_test::{SelfTestTimes, read_self_test_log};
    use rastai_node::jobs::supervisor::{JobEnvironment, JobOptions};
    use rastai_node::node::run_node;
    use rastai_proto::common::v1::{HardwareProfile, JobState, ResourceRequest, SelfTestVerdict};
    use rastai_proto::events::v1::JobProgress;
    use rastai_proto::node::v1::SignalJobRequest;
    use rastai_proto::node::v1::WatchLiveRequest;
    use rastai_proto::node::v1::live_event::Payload as LivePayload;
    use rastai_proto::node::v1::node_service_client::NodeServiceClient;
    use rastai_proto::node::v1::{GetHardwareRequest, JobInfo, JobKind, JobSignal, JobSpec, ListJobsRequest};
    use rastai_transport::grpc_channel::connect_grpc_channel;
    use serde_json::Value;
    use tokio::task::JoinHandle;
    use tonic::transport::Channel;

    use crate::common::{
        NvidiaSmi, TestFolder, kill_job_groups_under, machine_from_fixture, new_test_folder, start_node,
        test_node_options, test_paths, wait_until_socket_released, write_tool,
    };

    const TEST_FOLDER_PREFIX: &str = "rnst";
    /// The owner's box: the node picks cuda13 and tests NVIDIA GPUs 0 and 1.
    const TWO_GPU_FIXTURE: &str = "rtx5080_rtx3090_gfx1036";
    /// The iGPU alone: the node picks cpu, and AMD GPU 0 gets the pick's RRS-H4004 verdict.
    const IGPU_FIXTURE: &str = "gfx1036_igpu";
    const PICKED_ENVIRONMENT: &str = "cuda13";
    const TESTED_GPUS: [u32; 2] = [0, 1];
    const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
    /// Long enough that a test's launch never meets it unless the test is about it.
    const LONG: Duration = Duration::from_secs(120);
    /// The shortened clock of the tests about a hang.
    const SHORT_GPU_TIMEOUT: Duration = Duration::from_secs(2);
    const SHORT_START_TIMEOUT: Duration = Duration::from_secs(3);
    const SHORT_GRACE: Duration = Duration::from_millis(1500);
    /// With 3 s of extra warm-up per GPU: under it per GPU, over it for the whole run.
    const SLOW_RUN_GPU_TIMEOUT: Duration = Duration::from_secs(5);
    /// A launch imports torch first (a few seconds on a loaded machine); a hang test adds its timeouts.
    const WAIT_LIMIT: Duration = Duration::from_secs(120);
    const POLL: Duration = Duration::from_millis(50);
    const STAND_IN_WORKER: &str = "tests/support/self_test_worker.py";
    const CPU_PYTHON: &str = "../../.dev/envs/cpu/bin/python";
    const SCRIPT_FILE: &str = "script.json";
    const LAUNCH_RECORD_FILE: &str = "self-test-worker-record.jsonl";
    const PROFILE_FILE_MODE: u32 = 0o600;

    /// A node whose `cuda13` environment runs the stand-in worker. Dropping it kills every worker group under its
    /// folder before the node task, which alone knew them.
    struct SelfTestNode {
        /// Taken out by a restart, which keeps the folder and the workers.
        folder: Option<TestFolder>,
        paths: DataPaths,
        client: NodeServiceClient<Channel>,
        node: Option<JoinHandle<Result<(), NodeError>>>,
    }

    impl Drop for SelfTestNode {
        fn drop(&mut self) {
            if let Some(folder) = &self.folder {
                kill_job_groups_under(&folder.path);
            }
            if let Some(node) = &self.node {
                node.abort();
            }
        }
    }

    fn stand_in_environment(folder: &Path, script: &str) -> PathBuf {
        let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        let python = crate_folder.join(CPU_PYTHON);
        assert!(python.exists(), "{} is missing: run `just env-cpu`", python.display());
        let environment = folder.join("env");
        fs::create_dir_all(environment.join("bin")).unwrap();
        let script_path = folder.join(SCRIPT_FILE);
        fs::write(&script_path, script).unwrap();
        let launcher = format!(
            "#!/bin/sh\nexec '{}' -I '{}' --script '{}' \"$@\"\n",
            python.display(),
            crate_folder.join(STAND_IN_WORKER).display(),
            script_path.display()
        );
        write_tool(&environment.join("bin/python"), &launcher);
        environment
    }

    fn job_options(environment: PathBuf, environment_id: &str, times: SelfTestTimes, grace: Duration) -> JobOptions {
        JobOptions {
            worker_register_timeout: LONG,
            stop_grace: grace,
            host_reconnect_timeout: LONG,
            environments: vec![JobEnvironment {
                environment_id: environment_id.to_string(),
                folder: environment,
            }],
            downloads: production_download_job_options(),
            uv_environments: production_environment_options(),
            self_test: times,
        }
    }

    async fn start_in(
        folder: TestFolder,
        fixture: &str,
        script: &str,
        times: SelfTestTimes,
        grace: Duration,
    ) -> SelfTestNode {
        let environment = stand_in_environment(&folder.path, script);
        let sources = machine_from_fixture(fixture, &folder.path, NvidiaSmi::Recorded, TOOL_TIMEOUT);
        let mut options = test_node_options(&folder.path, sources);
        options.jobs = job_options(environment, PICKED_ENVIRONMENT, times, grace);
        let (node, client) = start_node(options).await;
        SelfTestNode {
            paths: test_paths(&folder.path),
            folder: Some(folder),
            client,
            node: Some(node),
        }
    }

    async fn start_self_test_node(script: &str, times: SelfTestTimes) -> SelfTestNode {
        start_in(
            new_test_folder(TEST_FOLDER_PREFIX),
            TWO_GPU_FIXTURE,
            script,
            times,
            LONG,
        )
        .await
    }

    /// Stops the node task and starts a new node on the same folder, as a node restart does. The workers are left
    /// as they are.
    async fn restart(mut node: SelfTestNode, script: &str, times: SelfTestTimes) -> SelfTestNode {
        let folder = node.folder.take().unwrap();
        let task = node.node.take().unwrap();
        task.abort();
        let _ = task.await;
        wait_until_socket_released(&node_socket_path(&node.paths)).await;
        start_in(folder, TWO_GPU_FIXTURE, script, times, LONG).await
    }

    fn times(start_timeout: Duration, gpu_timeout: Duration) -> SelfTestTimes {
        SelfTestTimes {
            start_timeout,
            gpu_timeout,
        }
    }

    fn self_test_spec() -> JobSpec {
        JobSpec {
            job_id: new_id(IdPrefix::Job).unwrap(),
            run_id: new_id(IdPrefix::Run).unwrap(),
            kind: JobKind::DoctorSelftest as i32,
            ..JobSpec::default()
        }
    }

    fn train_spec_on(gpu_indices: Vec<u32>) -> JobSpec {
        JobSpec {
            job_id: new_id(IdPrefix::Job).unwrap(),
            run_id: new_id(IdPrefix::Run).unwrap(),
            kind: JobKind::Train as i32,
            environment_id: PICKED_ENVIRONMENT.to_string(),
            resources: Some(ResourceRequest {
                gpu_indices,
                ..ResourceRequest::default()
            }),
            ..JobSpec::default()
        }
    }

    async fn start_job(node: &mut SelfTestNode, spec: JobSpec) -> JobInfo {
        node.client.start_job(spec).await.unwrap().into_inner()
    }

    async fn signal(node: &mut SelfTestNode, job_id: &str, signal: JobSignal) -> Option<String> {
        let request = SignalJobRequest {
            job_id: job_id.to_string(),
            signal: signal as i32,
        };
        let answer = node.client.signal_job(request).await.unwrap().into_inner();
        answer.diagnostic.map(|found| found.code)
    }

    async fn list_job(node: &mut SelfTestNode, job_id: &str) -> Option<JobInfo> {
        let jobs = node
            .client
            .list_jobs(ListJobsRequest {})
            .await
            .unwrap()
            .into_inner()
            .jobs;
        jobs.into_iter().find(|info| info.job_id == job_id)
    }

    fn is_ended(info: &JobInfo) -> bool {
        matches!(
            info.state(),
            JobState::Succeeded | JobState::Failed | JobState::Cancelled
        )
    }

    async fn wait_for_end(node: &mut SelfTestNode, job_id: &str, run_id: &str) -> JobInfo {
        let started = Instant::now();
        loop {
            if let Some(info) = list_job(node, job_id).await
                && is_ended(&info)
            {
                return info;
            }
            assert!(
                started.elapsed() < WAIT_LIMIT,
                "the self-test didn't end; its stderr.log:\n{}",
                stderr_log(&node.paths, run_id)
            );
            tokio::time::sleep(POLL).await;
        }
    }

    /// Waits until the run's log holds a verdict for `gpu_index` (`verdict`), or else its begun record.
    async fn wait_for_record(paths: &DataPaths, run_id: &str, job_id: &str, gpu_index: u32, verdict: bool) {
        let started = Instant::now();
        let log_path = run_events_log_path(paths, run_id);
        loop {
            let log = read_self_test_log(&log_path, job_id);
            let found = if verdict {
                log.verdicts.iter().any(|written| written.gpu_index == gpu_index)
            } else {
                log.begun.contains(&gpu_index)
            };
            if found {
                return;
            }
            assert!(started.elapsed() < WAIT_LIMIT, "no record for GPU {gpu_index}");
            tokio::time::sleep(POLL).await;
        }
    }

    async fn hardware(node: &mut SelfTestNode) -> HardwareProfile {
        let answer = node
            .client
            .get_hardware(GetHardwareRequest {})
            .await
            .unwrap()
            .into_inner();
        answer.hardware.unwrap()
    }

    fn verdict_of(profile: &HardwareProfile, gpu_index: u32) -> Option<SelfTestVerdict> {
        profile
            .self_tests
            .iter()
            .find(|verdict| verdict.gpu_index == gpu_index)
            .cloned()
    }

    fn verdict_code(profile: &HardwareProfile, gpu_index: u32) -> String {
        let verdict = verdict_of(profile, gpu_index).expect("the GPU has a verdict");
        verdict.diagnostic.map(|found| found.code).unwrap_or_default()
    }

    /// The GPU lists of the run's launches, in order, as the stand-in worker recorded them.
    fn launches(paths: &DataPaths, run_id: &str) -> Vec<Vec<u32>> {
        let text = fs::read_to_string(run_dir(paths, run_id).join(LAUNCH_RECORD_FILE)).unwrap_or_default();
        text.lines()
            .map(|line| {
                let entry: Value = serde_json::from_str(line).unwrap();
                let indices = entry["gpu_indices"].as_array().unwrap();
                indices.iter().map(|index| index.as_u64().unwrap() as u32).collect()
            })
            .collect()
    }

    fn stderr_log(paths: &DataPaths, run_id: &str) -> String {
        fs::read_to_string(run_dir(paths, run_id).join("stderr.log")).unwrap_or_default()
    }

    fn error_code(info: &JobInfo) -> String {
        info.last_error
            .as_ref()
            .map(|found| found.code.clone())
            .unwrap_or_default()
    }

    fn error_message(info: &JobInfo) -> String {
        info.last_error
            .as_ref()
            .map(|found| found.message.clone())
            .unwrap_or_default()
    }

    fn profile_file(paths: &DataPaths) -> Value {
        serde_json::from_str(&fs::read_to_string(hardware_profile_path(paths)).unwrap()).unwrap()
    }

    /// Runs one self-test to its end and returns its JobInfo with its run id.
    async fn run_self_test(node: &mut SelfTestNode) -> (JobInfo, String) {
        let spec = self_test_spec();
        let run_id = spec.run_id.clone();
        let started = start_job(node, spec.clone()).await;
        assert_ne!(started.state(), JobState::Failed, "{:?}", started.last_error);
        (wait_for_end(node, &spec.job_id, &run_id).await, run_id)
    }

    // ---- Healthy GPUs ----

    // Two healthy GPUs: one launch for both, the job succeeds, each gets a usable verdict in the live profile, and
    // hardware_profile.json (mode 0600) names the job, its GPUs and its environment. job.json's spec names the GPUs
    // the node filled in from its pick.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn healthy_gpus_pass_in_one_launch_and_the_profile_file_names_the_job() {
        let mut node = start_self_test_node("{}", times(LONG, LONG)).await;
        let before = hardware(&mut node).await;
        assert_eq!(before.self_test_unix_ms, 0);
        assert!(verdict_of(&before, 0).is_none(), "{before:?}");
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(
            info.state(),
            JobState::Succeeded,
            "{:?}\n{}",
            info.last_error,
            stderr_log(&node.paths, &run_id)
        );
        assert_eq!(launches(&node.paths, &run_id), vec![TESTED_GPUS.to_vec()]);
        let after = hardware(&mut node).await;
        assert!(after.self_test_unix_ms > 0);
        for gpu_index in TESTED_GPUS {
            let verdict = verdict_of(&after, gpu_index).unwrap();
            assert!(verdict.usable, "{verdict:?}");
            assert!(verdict.diagnostic.is_none(), "{verdict:?}");
        }
        let written = profile_file(&node.paths);
        assert_eq!(written["format_version"], 1);
        assert_eq!(written["self_test"]["job_id"], info.job_id.as_str());
        assert_eq!(written["self_test"]["environment_id"], PICKED_ENVIRONMENT);
        assert_eq!(written["self_test"]["gpu_indices"], serde_json::json!([0, 1]));
        assert_eq!(written["hardware"]["self_tests"].as_array().unwrap().len(), 2);
        let mode = fs::metadata(hardware_profile_path(&node.paths))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, PROFILE_FILE_MODE);
        let job_file = read_job_file(&job_file_path(&run_dir(&node.paths, &run_id))).unwrap();
        assert_eq!(job_file.final_state, "succeeded");
        assert_eq!(job_file.environment_id, PICKED_ENVIRONMENT);
        assert_eq!(job_file.job_spec["resources"]["gpu_indices"], serde_json::json!([0, 1]));
    }

    // The verdicts outlive a node restart while nothing they depend on changed, and are dropped as stale when the
    // file's driver differs from the new detection's (contracts 4.4, "Across restarts").
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn verdicts_survive_a_restart_and_are_dropped_when_the_driver_changed() {
        let mut node = start_self_test_node("{}", times(LONG, LONG)).await;
        let (info, _) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Succeeded);
        let tested = hardware(&mut node).await;
        let mut node = restart(node, "{}", times(LONG, LONG)).await;
        let restarted = hardware(&mut node).await;
        assert_eq!(restarted.self_test_unix_ms, tested.self_test_unix_ms);
        assert_eq!(restarted.self_tests, tested.self_tests);
        let path = hardware_profile_path(&node.paths);
        let mut written = profile_file(&node.paths);
        written["hardware"]["driver_version"] = Value::from("1.0.0");
        fs::write(&path, serde_json::to_vec(&written).unwrap()).unwrap();
        let mut node = restart(node, "{}", times(LONG, LONG)).await;
        let stale = hardware(&mut node).await;
        assert_eq!(stale.self_test_unix_ms, 0);
        assert!(verdict_of(&stale, 1).is_none(), "{stale:?}");
    }

    // ---- A GPU that hangs or crashes ----

    // GPU 0 hangs: the watchdog kills the launch after the GPU clock, GPU 0 gets RRS-H1003 with that clock as its
    // budget, and the next launch tests GPU 1 alone and writes `completed` (contracts 4.4, walk-through (a)).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_hung_gpu_is_timed_out_and_the_next_launch_tests_the_rest() {
        let mut node = start_self_test_node(r#"{"hang_gpus": [0]}"#, times(LONG, SHORT_GPU_TIMEOUT)).await;
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &run_id), vec![vec![0, 1], vec![1]]);
        let profile = hardware(&mut node).await;
        let timed_out = verdict_of(&profile, 0).unwrap();
        assert!(!timed_out.usable);
        let found = timed_out.diagnostic.unwrap();
        assert_eq!(found.code, "RRS-H1003");
        assert!(found.message.contains("longer than 2 seconds"), "{}", found.message);
        assert!(verdict_of(&profile, 1).unwrap().usable);
        // One job.progress for the relaunch (4.4, "The node's verdicts"): its queue keeps it until WatchLive takes it.
        let progress = relaunch_progress(&mut node, &info.job_id).await;
        assert_eq!(
            progress.message,
            "GPU 0 timed out (RRS-H1003); starting the next launch for GPUs 1"
        );
        assert!((progress.fraction - 0.5).abs() < f32::EPSILON, "{progress:?}");
    }

    /// The first `job.progress` of the job on WatchLive.
    async fn relaunch_progress(node: &mut SelfTestNode, job_id: &str) -> JobProgress {
        let mut live = node.client.watch_live(WatchLiveRequest {}).await.unwrap().into_inner();
        let started = Instant::now();
        loop {
            let left = WAIT_LIMIT.saturating_sub(started.elapsed());
            let next = tokio::time::timeout(left, live.message()).await;
            let event = next.expect("no job.progress came").unwrap().expect("WatchLive ended");
            if event.job_id != job_id {
                continue;
            }
            if let Some(LivePayload::JobProgress(progress)) = event.payload {
                return progress;
            }
        }
    }

    // A slow but healthy GPU: each GPU's checks take more than half the per-GPU clock and the whole run takes more
    // than one clock. The clock restarts at each begun record and verdict, so no GPU is blamed and one launch passes
    // both (contracts 4.4, "The node's watchdog").
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_run_longer_than_one_clock_passes_when_each_gpu_is_within_it() {
        let script = r#"{"slow_gpus": [0, 1], "slow_seconds": 3}"#;
        let mut node = start_self_test_node(script, times(LONG, SLOW_RUN_GPU_TIMEOUT)).await;
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &run_id), vec![TESTED_GPUS.to_vec()]);
        let profile = hardware(&mut node).await;
        assert!(verdict_of(&profile, 0).unwrap().usable, "{profile:?}");
        assert!(verdict_of(&profile, 1).unwrap().usable, "{profile:?}");
    }

    // GPU 0 crashes the worker: it gets RRS-H1002 ("the worker process died"), and the next launch tests GPU 1
    // (walk-through (b)). A job then naming GPU 0 is refused RRS-H1005 `failed`; one naming GPU 1 passes that check.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_crashing_gpu_is_blamed_and_then_no_job_runs_on_it() {
        let mut node = start_self_test_node(r#"{"crash_gpus": [0]}"#, times(LONG, LONG)).await;
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &run_id), vec![vec![0, 1], vec![1]]);
        let profile = hardware(&mut node).await;
        assert_eq!(verdict_code(&profile, 0), "RRS-H1002");
        let message = verdict_of(&profile, 0).unwrap().diagnostic.unwrap().message;
        assert!(message.contains("the worker process died"), "{message}");
        assert!(verdict_of(&profile, 1).unwrap().usable);
        let refused = start_job(&mut node, train_spec_on(vec![0])).await;
        assert_eq!(refused.state(), JobState::Failed);
        assert_eq!(error_code(&refused), "RRS-H1005");
        assert!(
            error_message(&refused).contains("(failed)"),
            "{}",
            error_message(&refused)
        );
        let allowed = start_job(&mut node, train_spec_on(vec![1])).await;
        assert_ne!(error_code(&allowed), "RRS-H1005");
        let on_the_cpu = start_job(&mut node, train_spec_on(Vec::new())).await;
        assert_ne!(error_code(&on_the_cpu), "RRS-H1005");
    }

    // The last GPU hangs: every GPU has a verdict but the run has no `completed`, so one last launch with an empty
    // list writes it.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_hang_on_the_last_gpu_ends_with_one_empty_launch() {
        let mut node = start_self_test_node(r#"{"hang_gpus": [1]}"#, times(LONG, SHORT_GPU_TIMEOUT)).await;
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &run_id), vec![vec![0, 1], Vec::new()]);
        let profile = hardware(&mut node).await;
        assert!(verdict_of(&profile, 0).unwrap().usable);
        assert_eq!(verdict_code(&profile, 1), "RRS-H1003");
    }

    // Every GPU hangs: one launch per GPU, each killed, then the empty last one (walk-through (c)).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn every_gpu_hanging_gives_each_a_timeout_in_one_launch_each() {
        let mut node = start_self_test_node(r#"{"hang_gpus": [0, 1]}"#, times(LONG, SHORT_GPU_TIMEOUT)).await;
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &run_id), vec![vec![0, 1], vec![1], Vec::new()]);
        let profile = hardware(&mut node).await;
        assert_eq!(verdict_code(&profile, 0), "RRS-H1003");
        assert_eq!(verdict_code(&profile, 1), "RRS-H1003");
    }

    // A hang before the first begun record (torch's start, device enumeration): the start clock kills it, no GPU is
    // blamed, the job fails RRS-J1003 "made no progress", nothing is relaunched and the profile is untouched
    // (walk-through (e)).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_hang_before_any_gpu_fails_the_job_and_blames_no_gpu() {
        let mut node = start_self_test_node(r#"{"hang_at_start": true}"#, times(SHORT_START_TIMEOUT, LONG)).await;
        let (info, run_id) = run_self_test(&mut node).await;
        assert_eq!(info.state(), JobState::Failed);
        assert_eq!(error_code(&info), "RRS-J1003");
        assert!(
            error_message(&info).contains("made no progress in 3 s"),
            "{}",
            error_message(&info)
        );
        assert_eq!(launches(&node.paths, &run_id).len(), 1);
        let profile = hardware(&mut node).await;
        assert_eq!(profile.self_test_unix_ms, 0);
        assert!(
            verdict_of(&profile, 0).is_none() && verdict_of(&profile, 1).is_none(),
            "{profile:?}"
        );
        assert!(!hardware_profile_path(&node.paths).exists());
    }

    // ---- Signals and refusals ----

    // While GPU 0 hangs, STOP and PAUSE aren't delivered to this kind (RRS-J0004). A CANCEL ends the job `cancelled`
    // after the grace period's KILL, the cancel's own: no GPU is blamed and no next launch starts.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_cancel_during_a_launch_starts_no_next_launch_and_blames_no_gpu() {
        let folder = new_test_folder(TEST_FOLDER_PREFIX);
        let mut node = start_in(
            folder,
            TWO_GPU_FIXTURE,
            r#"{"hang_gpus": [0]}"#,
            times(LONG, LONG),
            SHORT_GRACE,
        )
        .await;
        let spec = self_test_spec();
        start_job(&mut node, spec.clone()).await;
        wait_for_record(&node.paths, &spec.run_id, &spec.job_id, 0, false).await;
        assert_eq!(
            signal(&mut node, &spec.job_id, JobSignal::Stop).await.as_deref(),
            Some("RRS-J0004")
        );
        assert_eq!(
            signal(&mut node, &spec.job_id, JobSignal::Pause).await.as_deref(),
            Some("RRS-J0004")
        );
        assert_eq!(signal(&mut node, &spec.job_id, JobSignal::Cancel).await, None);
        let info = wait_for_end(&mut node, &spec.job_id, &spec.run_id).await;
        assert_eq!(info.state(), JobState::Cancelled, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &spec.run_id).len(), 1);
        let profile = hardware(&mut node).await;
        assert!(verdict_of(&profile, 0).is_none(), "{profile:?}");
    }

    // A self-test spec with a field the daemon leaves empty is refused `RRS-J0001` naming the field, before any
    // process starts.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_self_test_spec_with_arguments_is_refused_before_any_launch() {
        let mut node = start_self_test_node("{}", times(LONG, LONG)).await;
        let spec = JobSpec {
            arguments_json: "{}".to_string(),
            ..self_test_spec()
        };
        let refused = start_job(&mut node, spec.clone()).await;
        assert_eq!(refused.state(), JobState::Failed);
        assert_eq!(error_code(&refused), "RRS-J0001");
        assert!(
            error_message(&refused).contains("arguments_json"),
            "{}",
            error_message(&refused)
        );
        let with_gpus = JobSpec {
            resources: Some(ResourceRequest {
                gpu_indices: vec![1],
                ..ResourceRequest::default()
            }),
            ..self_test_spec()
        };
        let refused = start_job(&mut node, with_gpus).await;
        assert_eq!(error_code(&refused), "RRS-J0001");
        assert!(launches(&node.paths, &spec.run_id).is_empty());
    }

    // Before any self-test a GPU is untested (`not_tested`); a GPU the pick can't use has the pick's own RRS-H4004
    // verdict, and a job naming it is refused `unsupported`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn untested_and_unsupported_gpus_run_no_job() {
        let mut node = start_self_test_node("{}", times(LONG, LONG)).await;
        let untested = start_job(&mut node, train_spec_on(vec![1])).await;
        assert_eq!(error_code(&untested), "RRS-H1005");
        assert!(
            error_message(&untested).contains("(not_tested)"),
            "{}",
            error_message(&untested)
        );
        let folder = new_test_folder(TEST_FOLDER_PREFIX);
        let mut igpu = start_in(folder, IGPU_FIXTURE, "{}", times(LONG, LONG), LONG).await;
        let profile = hardware(&mut igpu).await;
        assert_eq!(verdict_code(&profile, 0), "RRS-H4004");
        assert!(!verdict_of(&profile, 0).unwrap().usable);
        let unsupported = start_job(&mut igpu, train_spec_on(vec![0])).await;
        assert_eq!(error_code(&unsupported), "RRS-H1005");
        assert!(
            error_message(&unsupported).contains("(unsupported)"),
            "{}",
            error_message(&unsupported)
        );
    }

    // ---- A node killed mid-job ----

    /// Gone, or a zombie no one has reaped: either way it no longer runs (the node's own reading, signals.rs).
    async fn wait_until_stopped(pid: u32) {
        let started = Instant::now();
        loop {
            let stopped = match fs::read_to_string(format!("/proc/{pid}/stat")) {
                Ok(stat) => stat
                    .rsplit_once(')')
                    .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
                Err(_) => true,
            };
            if stopped {
                return;
            }
            assert!(started.elapsed() < WAIT_LIMIT, "process {pid} still runs");
            tokio::time::sleep(POLL).await;
        }
    }

    /// A node on a runtime of its own, so the test can kill it the way a process dies: every task of it at once,
    /// the launch loop and the watchdog included (aborting the node's task alone would leave them running).
    struct OwnRuntimeNode {
        runtime: tokio::runtime::Runtime,
        client: NodeServiceClient<Channel>,
    }

    async fn start_on_own_runtime(folder: &Path, script: &str, times: SelfTestTimes) -> OwnRuntimeNode {
        let environment = stand_in_environment(folder, script);
        let sources = machine_from_fixture(TWO_GPU_FIXTURE, folder, NvidiaSmi::Recorded, TOOL_TIMEOUT);
        let mut options = test_node_options(folder, sources);
        options.jobs = job_options(environment, PICKED_ENVIRONMENT, times, LONG);
        let socket_path = node_socket_path(&options.paths);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.spawn(run_node(options));
        let started = Instant::now();
        loop {
            if let Ok(channel) = connect_grpc_channel(&socket_path).await {
                let client = NodeServiceClient::new(channel);
                return OwnRuntimeNode { runtime, client };
            }
            assert!(started.elapsed() < WAIT_LIMIT, "node.sock didn't answer");
            tokio::time::sleep(POLL).await;
        }
    }

    // The node dies while GPU 0 hangs and its worker lives on. The restarted node reattaches the launch, its watchdog
    // restarts the clocks and kills the hung launch: GPU 0 gets RRS-H1003 and, the launch having made progress, the
    // next launch tests GPU 1 and the job succeeds (contracts 4.4 "Launches" and "A node killed mid-job"; 9.1).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_reattached_launch_that_hangs_is_timed_out_and_the_next_launch_tests_the_rest() {
        let script = r#"{"hang_gpus": [0]}"#;
        let folder = new_test_folder(TEST_FOLDER_PREFIX);
        let paths = test_paths(&folder.path);
        let mut first = start_on_own_runtime(&folder.path, script, times(LONG, LONG)).await;
        let spec = self_test_spec();
        first.client.start_job(spec.clone()).await.unwrap();
        wait_for_record(&paths, &spec.run_id, &spec.job_id, 0, false).await;
        first.runtime.shutdown_background();
        wait_until_socket_released(&node_socket_path(&paths)).await;
        let mut node = start_in(folder, TWO_GPU_FIXTURE, script, times(LONG, SHORT_GPU_TIMEOUT), LONG).await;
        let info = wait_for_end(&mut node, &spec.job_id, &spec.run_id).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &spec.run_id), vec![vec![0, 1], vec![1]]);
        let profile = hardware(&mut node).await;
        assert_eq!(verdict_code(&profile, 0), "RRS-H1003");
        assert!(verdict_of(&profile, 1).unwrap().usable, "{profile:?}");
    }

    // The node dies while GPU 0 hangs and its worker lives on; the restarted node reattaches the launch, and then the
    // worker crashes. A reattached launch that vanishes with a GPU in progress and no final run state is a crash, as a
    // spawned one is: GPU 0 gets RRS-H1002, and the next launch tests GPU 1 (contracts 4.4, "A node killed mid-job").
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_reattached_launch_that_crashes_blames_the_gpu_in_progress() {
        let script = r#"{"hang_gpus": [0]}"#;
        let folder = new_test_folder(TEST_FOLDER_PREFIX);
        let paths = test_paths(&folder.path);
        let mut first = start_on_own_runtime(&folder.path, script, times(LONG, LONG)).await;
        let spec = self_test_spec();
        first.client.start_job(spec.clone()).await.unwrap();
        wait_for_record(&paths, &spec.run_id, &spec.job_id, 0, false).await;
        let worker_pid = read_job_file(&job_file_path(&run_dir(&paths, &spec.run_id)))
            .unwrap()
            .pid;
        first.runtime.shutdown_background();
        wait_until_socket_released(&node_socket_path(&paths)).await;
        let mut node = start_in(folder, TWO_GPU_FIXTURE, script, times(LONG, LONG), LONG).await;
        // node.sock answers only after the reattach entered the job, so the crash lands on a reattached launch.
        let status = std::process::Command::new("kill")
            .args(["-s", "SEGV", &worker_pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        let info = wait_for_end(&mut node, &spec.job_id, &spec.run_id).await;
        assert_eq!(info.state(), JobState::Succeeded, "{:?}", info.last_error);
        assert_eq!(launches(&node.paths, &spec.run_id), vec![vec![0, 1], vec![1]]);
        let profile = hardware(&mut node).await;
        assert_eq!(verdict_code(&profile, 0), "RRS-H1002", "{profile:?}");
        assert!(verdict_of(&profile, 1).unwrap().usable, "{profile:?}");
    }

    // The node dies while GPU 1 is in progress and its worker dies too: the restarted node applies GPU 0's verdict
    // from the log, blames no GPU for the death, starts no further launch, and finalizes the job `failed` with
    // RRS-J3002 (contracts 4.4, "A node killed mid-job"; walk-through (d)).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment: just test-node-jobs"]
    async fn a_node_killed_mid_job_applies_the_logged_verdicts_at_its_restart() {
        let script = r#"{"hang_gpus": [1]}"#;
        let folder = new_test_folder(TEST_FOLDER_PREFIX);
        let paths = test_paths(&folder.path);
        let mut first = start_on_own_runtime(&folder.path, script, times(LONG, LONG)).await;
        let spec = self_test_spec();
        first.client.start_job(spec.clone()).await.unwrap();
        wait_for_record(&paths, &spec.run_id, &spec.job_id, 1, false).await;
        // The node dies first, then its worker: nothing of the first node sees the worker go. The restart waits until
        // the worker no longer runs, so the new node finds it gone rather than reattaching a dying process.
        let worker_pid = read_job_file(&job_file_path(&run_dir(&paths, &spec.run_id)))
            .unwrap()
            .pid;
        first.runtime.shutdown_background();
        kill_job_groups_under(&folder.path);
        wait_until_stopped(worker_pid).await;
        wait_until_socket_released(&node_socket_path(&paths)).await;
        let mut node = start_in(folder, TWO_GPU_FIXTURE, script, times(LONG, LONG), LONG).await;
        let info = wait_for_end(&mut node, &spec.job_id, &spec.run_id).await;
        assert_eq!(info.state(), JobState::Failed);
        assert_eq!(error_code(&info), "RRS-J3002");
        let profile = hardware(&mut node).await;
        assert!(verdict_of(&profile, 0).unwrap().usable, "{profile:?}");
        assert!(verdict_of(&profile, 1).is_none(), "{profile:?}");
        assert!(profile.self_test_unix_ms > 0);
        assert_eq!(launches(&node.paths, &spec.run_id).len(), 1);
    }
}
