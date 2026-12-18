//! `system.doctor` through the daemon (contracts 6.7; 4.4, "The `doctor_selftest` job"; plan M2-20 part C, the L1
//! test of the self-test): the daemon submits a `doctor_selftest` job and its run, the embedded node runs the real
//! worker in the cpu environment, and once the job has ended the node's live profile and `hardware_profile.json`
//! record the self-test. This box has no GPU, so the node picks `cpu` and the worker runs its CPU smoke check: no GPU
//! verdict is possible here, only the self-test's time and the file (GPU verdicts are the node's tests and the
//! nightly GPU run).
//!
//! The tests need the cpu environment's Python (`just env-cpu`), so they are `#[ignore]`d and `just test-daemon-jobs`
//! runs them. Linux only, like the node they run.

#[cfg(target_os = "linux")]
mod common;

#[cfg(target_os = "linux")]
#[allow(clippy::unwrap_used)]
mod on_linux {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use rastai_core::paths::{DataPaths, environments_dir, hardware_profile_path, run_dir};
    use rastai_core::principal::owner_principal;
    use rastai_core::scopes::Scope;
    use rastai_proto::commands::v1::ExecuteResponse;
    use rastai_server::daemon::RunningDaemon;
    use rastai_server::nodes::node_links::{embedded_node_id, get_hardware_on_node, link_is_connected};
    use rastai_server::scheduler::self_tests::{
        automatic_run_is_bounded, live_self_test, remember_automatic_run, submit_self_test,
    };
    use rastai_server::server_state::StartJobPause;
    use rastai_store::index::reads::{list_table_rows, open_index_reader};
    use rastai_store::index::runs::{JobRow, RunRow, get_job, get_run};
    use rastai_store::index::writes::IndexWrite;
    use rastai_store::writer_thread::write_index;
    use serde_json::{Value, json};
    use tokio::sync::oneshot;

    use crate::common::{
        JobGroupGuard, execute_request, ok_result, remove_test_folder, response_codes, run_command, start_test_daemon,
        stop_test_daemon, test_paths, token_principal,
    };

    const CPU_PYTHON: &str = "../../.dev/envs/cpu/bin/python";
    const ENVIRONMENT_FOLDER: &str = "cpu-dev";
    const RUN_LIMIT: Duration = Duration::from_secs(300);
    const POLL: Duration = Duration::from_millis(100);
    const EXECUTABLE_MODE: u32 = 0o755;
    const ENDED_JOB_STATES: &[&str] = &["succeeded", "failed", "cancelled"];

    async fn start_daemon_with_cpu_environment(paths: &DataPaths) -> RunningDaemon {
        let python = Path::new(env!("CARGO_MANIFEST_DIR")).join(CPU_PYTHON);
        assert!(python.exists(), "{} is missing: run `just env-cpu`", python.display());
        let bin = environments_dir(paths).join(ENVIRONMENT_FOLDER).join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let launcher = bin.join("python");
        std::fs::write(&launcher, format!("#!/bin/sh\nexec '{}' \"$@\"\n", python.display())).unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(EXECUTABLE_MODE)).unwrap();
        let running = start_test_daemon(paths).await;
        wait_for_embedded_node(&running).await;
        running
    }

    async fn wait_for_embedded_node(running: &RunningDaemon) {
        let started = Instant::now();
        let node_id = embedded_node_id(&running.server);
        while !link_is_connected(&running.server, &node_id) {
            assert!(started.elapsed() < RUN_LIMIT, "the embedded node didn't connect");
            tokio::time::sleep(POLL).await;
        }
    }

    async fn doctor(running: &RunningDaemon, arguments: Value, dry_run: bool) -> ExecuteResponse {
        let mut request = execute_request("system.doctor", &arguments.to_string());
        request.dry_run = dry_run;
        run_command(&running.server, &owner_principal(), request).await
    }

    fn job_row(running: &RunningDaemon, job_id: &str) -> JobRow {
        let reader = open_index_reader(&running.server.store.index_readers).unwrap();
        get_job(&reader, job_id).unwrap().unwrap()
    }

    fn run_row(running: &RunningDaemon, run_id: &str) -> Option<RunRow> {
        let reader = open_index_reader(&running.server.store.index_readers).unwrap();
        get_run(&reader, run_id).unwrap()
    }

    fn stderr_log(paths: &DataPaths, run_id: &str) -> String {
        std::fs::read_to_string(run_dir(paths, run_id).join("stderr.log")).unwrap_or_default()
    }

    async fn wait_for_job_end(running: &RunningDaemon, paths: &DataPaths, job_id: &str, run_id: &str) -> JobRow {
        let started = Instant::now();
        loop {
            let job = job_row(running, job_id);
            if ENDED_JOB_STATES.contains(&job.state.as_str()) {
                return job;
            }
            assert!(
                started.elapsed() < RUN_LIMIT,
                "job {job:?}; its stderr.log:\n{}",
                stderr_log(paths, run_id)
            );
            tokio::time::sleep(POLL).await;
        }
    }

    // The L1 test of the self-test (change entry M2-20, "The L1 tests", (1)): system.doctor on the cpu environment
    // answers the node, its backend and a new doctor_selftest run with the job's id; the job succeeds, and then the
    // node's profile has `self_test_unix_ms` set and hardware_profile.json names the job. A dry run before it starts
    // nothing.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment (just env-cpu); just test-daemon-jobs runs it"]
    async fn system_doctor_runs_the_self_test_and_the_profile_records_it() {
        let paths = test_paths("dj-doctor");
        let _jobs = JobGroupGuard::for_paths(&paths);
        let running = start_daemon_with_cpu_environment(&paths).await;
        let node_id = embedded_node_id(&running.server);

        let dry = doctor(&running, json!({}), true).await;
        let dry_result = ok_result(&dry);
        assert_eq!(dry_result["node_id"], node_id.as_str());
        assert_eq!(dry_result["backend"], "cpu");
        assert_eq!(dry_result["run_id"], "");
        assert!(dry.job_id.is_empty());

        let started = doctor(&running, json!({"node_id": node_id}), false).await;
        let result = ok_result(&started);
        let run_id = result["run_id"].as_str().unwrap().to_string();
        assert_eq!(result["backend"], "cpu");
        assert!(!started.job_id.is_empty());
        assert_eq!(run_row(&running, &run_id).unwrap().kind, "doctor_selftest");

        let job = wait_for_job_end(&running, &paths, &started.job_id, &run_id).await;
        assert_eq!(job.state, "succeeded", "{job:?}\n{}", stderr_log(&paths, &run_id));
        assert_eq!(job.kind, "doctor_selftest");
        let hardware = get_hardware_on_node(&running.server, &node_id).await.unwrap();
        assert!(hardware.hardware.unwrap().self_test_unix_ms > 0);
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(hardware_profile_path(&paths)).unwrap()).unwrap();
        assert_eq!(written["self_test"]["job_id"], started.job_id.as_str());
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }

    // A second system.doctor while the node's self-test is live answers with that job and its run, never a second
    // job (contracts 6.7). The first job's StartJob is held at the test seam, so the scheduler holds its launch lock
    // and the job can't end: the second call waits for that lock and then finds the first job live.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment (just env-cpu); just test-daemon-jobs runs it"]
    async fn pressing_twice_while_one_is_live_answers_the_same_job() {
        let paths = test_paths("dj-twice");
        let _jobs = JobGroupGuard::for_paths(&paths);
        let running = start_daemon_with_cpu_environment(&paths).await;
        let (reached_sender, reached) = oneshot::channel();
        let (resume, resume_receiver) = oneshot::channel();
        let pause = StartJobPause {
            reached: reached_sender,
            resume: resume_receiver,
        };
        *running.server.start_job_pause.lock().unwrap() = Some(pause);
        let first = doctor(&running, json!({}), false).await;
        let first_result = ok_result(&first);
        reached.await.unwrap();
        assert_eq!(job_row(&running, &first.job_id).state, "queued");
        let server = Arc::clone(&running.server);
        let second = tokio::spawn(async move {
            let request = execute_request("system.doctor", "{}");
            run_command(&server, &owner_principal(), request).await
        });
        resume.send(()).unwrap();
        let second = second.await.unwrap();
        let second_result = ok_result(&second);
        assert_eq!(second.job_id, first.job_id);
        assert_eq!(second_result["run_id"], first_result["run_id"]);
        let run_id = first_result["run_id"].as_str().unwrap();
        wait_for_job_end(&running, &paths, &first.job_id, run_id).await;
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }

    // An unknown node is RRS-N0008; cancelling the job needs `system.admin` as well as `training` (6.4's job.cancel
    // map: doctor_selftest → system.doctor).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the cpu environment (just env-cpu); just test-daemon-jobs runs it"]
    async fn an_unknown_node_is_refused_and_a_cancel_needs_system_admin() {
        let paths = test_paths("dj-refusals");
        let _jobs = JobGroupGuard::for_paths(&paths);
        let running = start_daemon_with_cpu_environment(&paths).await;
        let unknown = doctor(&running, json!({"node_id": "node_nope"}), false).await;
        assert_eq!(response_codes(&unknown), ["RRS-N0008"]);
        let started = doctor(&running, json!({}), false).await;
        let run_id = ok_result(&started)["run_id"].as_str().unwrap().to_string();
        let cancel = execute_request("job.cancel", &json!({"job_id": started.job_id}).to_string());
        let training_only = token_principal(vec![Scope::Training]);
        let refused = run_command(&running.server, &training_only, cancel.clone()).await;
        assert_eq!(response_codes(&refused), ["RRS-C1005"]);
        let both = token_principal(vec![Scope::Training, Scope::SystemAdmin]);
        let answered = run_command(&running.server, &both, cancel).await;
        assert!(
            answered.ok || response_codes(&answered) == ["RRS-J0004"],
            "{:?}",
            answered.diagnostics
        );
        wait_for_job_end(&running, &paths, &started.job_id, &run_id).await;
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }

    // ---- Without the cpu environment: the daemon's own rules ----

    /// A node id the daemon doesn't know, so the scheduler never launches its rows: they stay as the test writes
    /// them.
    const UNCONNECTED_NODE: &str = "node_not_connected";

    async fn set_job_state(running: &RunningDaemon, job_id: &str, state: &str) {
        let row = JobRow {
            state: state.to_string(),
            ..job_row(running, job_id)
        };
        write_index(&running.server.store.index, IndexWrite::UpsertJob(row))
            .await
            .unwrap();
    }

    // A dry run asks the node and writes nothing: no job and no run (contracts 6.7; the crate rule on dry runs).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dry_run_writes_no_job_and_no_run() {
        let paths = test_paths("dj-dry");
        let running = start_test_daemon(&paths).await;
        wait_for_embedded_node(&running).await;
        let dry = doctor(&running, json!({}), true).await;
        assert!(dry.ok, "{:?}", dry.diagnostics);
        assert!(dry.job_id.is_empty());
        {
            let reader = open_index_reader(&running.server.store.index_readers).unwrap();
            assert!(list_table_rows(&reader, "jobs").unwrap().is_empty());
            assert!(list_table_rows(&reader, "runs").unwrap().is_empty());
        }
        let runs_folder = run_dir(&paths, "");
        let run_folders = std::fs::read_dir(&runs_folder).map_or(0, |entries| entries.count());
        assert_eq!(run_folders, 0, "a dry run makes no run folder");
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }

    // A queued doctor_selftest row is live (6.7: "a job still queued in the daemon ... included"): a second submit
    // answers with it and submits nothing, and says it didn't submit it. A final row is not live.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_queued_self_test_is_live_and_a_second_submit_answers_it() {
        let paths = test_paths("dj-queued");
        let running = start_test_daemon(&paths).await;
        let first = submit_self_test(&running.server, UNCONNECTED_NODE, "").await.unwrap();
        assert!(first.submitted);
        assert_eq!(job_row(&running, &first.job_id).state, "queued");
        let live = live_self_test(&running.server, UNCONNECTED_NODE).unwrap().unwrap();
        assert_eq!(live.job_id, first.job_id);
        let second = submit_self_test(&running.server, UNCONNECTED_NODE, "").await.unwrap();
        assert_eq!(second.job_id, first.job_id);
        assert_eq!(second.run_id, first.run_id);
        assert!(!second.submitted);
        set_job_state(&running, &first.job_id, "failed").await;
        assert!(live_self_test(&running.server, UNCONNECTED_NODE).unwrap().is_none());
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }

    // The automatic run's bound (4.4; 14 row 30): once the automatic run this daemon submitted for a node ends failed
    // or cancelled, no further one until the daemon restarts; one that succeeded or is still live doesn't bound it.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_automatic_runs_bound_holds_after_it_failed_or_was_cancelled() {
        let paths = test_paths("dj-bound");
        let running = start_test_daemon(&paths).await;
        let server = &running.server;
        assert!(
            !automatic_run_is_bounded(server, UNCONNECTED_NODE).unwrap(),
            "nothing remembered yet"
        );
        let job = submit_self_test(server, UNCONNECTED_NODE, "").await.unwrap();
        remember_automatic_run(server, UNCONNECTED_NODE, &job.job_id);
        let cases = [
            ("queued", false),
            ("running", false),
            ("succeeded", false),
            ("failed", true),
            ("cancelled", true),
        ];
        for (state, bounded) in cases {
            set_job_state(&running, &job.job_id, state).await;
            assert_eq!(
                automatic_run_is_bounded(server, UNCONNECTED_NODE).unwrap(),
                bounded,
                "{state}"
            );
        }
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }
}
