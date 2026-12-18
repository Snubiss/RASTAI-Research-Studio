//! `system.bundle` end to end in process (M2-20; contracts 6.7, issue #76): a bundle written through
//! `execute_command` lists, with `list_zip_entries`, exactly the entries its manifest names, each read back with
//! `copy_zip_entry`; marker bytes planted under `<config>/auth/` and `<data>/plugin-data/` (and the owner token) are
//! nowhere in the zip's bytes; the path rules and the dry run. Each test starts a daemon on its own folders.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use rastai_core::paths::{DataPaths, daemon_log_path, owner_token_path};
use rastai_core::principal::owner_principal;
use rastai_formats::byte_source::{SliceSource, VecSink};
use rastai_formats::limits::ImportLimits;
use rastai_formats::zip::reader::{copy_zip_entry, list_zip_entries};
use rastai_server::server_state::Server;
use rastai_server::support_bundle::{BUNDLE_FAILED_JOBS, failed_jobs_filter};
use rastai_store::index::reads::open_index_reader;
use rastai_store::index::runs::{JobRow, RunRow, list_jobs};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;
use serde_json::{Value, json};

use crate::common::{
    execute_request, ok_result, remove_test_folder, response_codes, run_command, start_test_daemon, stop_test_daemon,
    test_paths,
};

const BUNDLE_COMMAND: &str = "system.bundle";
/// Planted in every file the bundle must never read. Stored entries aren't compressed, so a byte search of the zip
/// finds it if any entry holds it.
const MARKER: &[u8] = b"rastai-bundle-marker-6f1d0c2a";
const OUTSIDE_FOLDER: &str = "outside";
/// More failed jobs than the bundle reads, and two on another node.
const FAILED_JOBS_WRITTEN: usize = 14;
const OTHER_NODE_ID: &str = "node_01JA2B3C4D5E6F7G8H9J0K1M2P";
/// Files under `<config>/auth/` and `<data>/plugin-data/` that only the marker test writes.
const AUTH_MARKER_FILES: &[&str] = &["secrets.enc", "secrets.key", "marker.txt"];
const PLUGIN_DATA_MARKER_FILE: &str = "plugin-data/org.example.plugin/state.json";
/// Entries every bundle of a test daemon holds (contracts 6.7's table), the logs and profile aside.
const ALWAYS_THERE: &[&str] = &[
    "manifest.json",
    "versions.json",
    "settings.json",
    "hardware/hardware.json",
    "failed-jobs/jobs.json",
];

fn outside_folder(paths: &DataPaths) -> PathBuf {
    let folder = paths.data.parent().unwrap().join(OUTSIDE_FOLDER);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn plant_markers(paths: &DataPaths) {
    let auth = paths.config.join("auth");
    fs::create_dir_all(&auth).unwrap();
    for name in AUTH_MARKER_FILES {
        let path = auth.join(name);
        // The daemon may have made secrets files of its own; the marker goes at their end.
        let mut bytes = fs::read(&path).unwrap_or_default();
        bytes.extend_from_slice(MARKER);
        fs::write(&path, bytes).unwrap();
    }
    let plugin_file = paths.data.join(PLUGIN_DATA_MARKER_FILE);
    fs::create_dir_all(plugin_file.parent().unwrap()).unwrap();
    fs::write(plugin_file, MARKER).unwrap();
}

async fn make_bundle(server: &Server, path: &Path) -> Value {
    let arguments = json!({"path": path.to_string_lossy()}).to_string();
    ok_result(&run_command(server, &owner_principal(), execute_request(BUNDLE_COMMAND, &arguments)).await)
}

/// Every entry's name and bytes, in the zip's order.
fn read_entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let source = SliceSource { bytes: zip };
    let limits = ImportLimits::default();
    let mut entries = Vec::new();
    for entry in list_zip_entries(&source, &limits).unwrap() {
        let mut sink = VecSink { bytes: Vec::new() };
        copy_zip_entry(&source, &entry, &mut sink, &limits).unwrap();
        assert_eq!(sink.bytes.len() as u64, entry.uncompressed_bytes);
        entries.push((entry.path, sink.bytes));
    }
    entries
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bundle_lists_its_entries_and_holds_nothing_from_auth_or_plugin_data() {
    let paths = test_paths("bundle-markers");
    let running = start_test_daemon(&paths).await;
    plant_markers(&paths);
    let target = outside_folder(&paths).join("bundle.zip");
    let result = make_bundle(&running.server, &target).await;
    let written = fs::canonicalize(&target).unwrap();
    assert_eq!(result["path"], written.to_string_lossy().as_ref());
    let zip = fs::read(&target).unwrap();
    assert_eq!(result["size_bytes"], zip.len() as u64);

    let entries = read_entries(&zip);
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    let manifest: Value = serde_json::from_slice(&entries[0].1).unwrap();
    // The manifest names every other entry, in the zip's order, with its size.
    let listed: Vec<(String, u64)> = manifest["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["name"].as_str().unwrap().to_string(),
                entry["size_bytes"].as_u64().unwrap(),
            )
        })
        .collect();
    let read: Vec<(String, u64)> = entries[1..]
        .iter()
        .map(|(name, bytes)| (name.clone(), bytes.len() as u64))
        .collect();
    assert_eq!(listed, read);
    for name in ALWAYS_THERE {
        assert!(names.contains(name), "{name} is missing from {names:?}");
    }
    if daemon_log_path(&paths).exists() {
        assert!(names.contains(&"logs/daemon.jsonl"));
    }
    for name in &names {
        let allowed = ALWAYS_THERE.contains(name)
            || name.starts_with("logs/")
            || *name == "hardware/hardware_profile.json"
            || name.starts_with("failed-jobs/");
        assert!(allowed, "unexpected entry {name}");
    }

    assert!(!contains(&zip, MARKER), "a marker reached the zip");
    let owner_token = fs::read_to_string(owner_token_path(&paths)).unwrap();
    assert!(
        !contains(&zip, owner_token.trim().as_bytes()),
        "the owner token reached the zip"
    );
    // Only the zip is left in the folder: the `.partial` file is gone.
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);

    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_path_rules_and_the_dry_run() {
    let paths = test_paths("bundle-paths");
    let running = start_test_daemon(&paths).await;
    let outside = outside_folder(&paths);
    fs::write(outside.join("taken.zip"), b"x").unwrap();
    let refused = [
        "bundle.zip".to_string(),
        format!("{}/", outside.display()),
        format!("{}/missing/bundle.zip", outside.display()),
        format!("{}/taken.zip", outside.display()),
        format!("{}/bundle.zip", paths.data.display()),
        format!("{}/bundle.zip", paths.config.display()),
    ];
    for path in &refused {
        let arguments = json!({"path": path}).to_string();
        let response = run_command(
            &running.server,
            &owner_principal(),
            execute_request(BUNDLE_COMMAND, &arguments),
        )
        .await;
        assert_eq!(response_codes(&response), ["RRS-C0002"], "{path}");
        assert_eq!(response.diagnostics[0].path, "/path", "{path}");
    }

    let target = outside.join("dry.zip");
    // Given as `<outside>/./dry.zip`: the dry run answers the path a real run would write (review round 1).
    let given = format!("{}/./dry.zip", outside.display());
    let canonical = fs::canonicalize(&outside).unwrap().join("dry.zip");
    let mut request = execute_request(BUNDLE_COMMAND, &json!({"path": given}).to_string());
    request.dry_run = true;
    let dry = ok_result(&run_command(&running.server, &owner_principal(), request).await);
    assert_eq!(dry["size_bytes"], 0);
    assert_eq!(dry["path"], canonical.to_string_lossy().as_ref());
    assert!(!target.exists());
    // Only taken.zip: the dry run wrote nothing.
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    let request = execute_request(BUNDLE_COMMAND, &json!({"path": given}).to_string());
    let real = ok_result(&run_command(&running.server, &owner_principal(), request).await);
    assert_eq!(real["path"], dry["path"]);
    assert!(target.exists());

    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

/// Review round 2: with more failed jobs than `BUNDLE_FAILED_JOBS` in the index, the bundle reads only that many rows,
/// the embedded node's newest, and lists them in `failed-jobs/jobs.json`.
#[tokio::test(flavor = "multi_thread")]
async fn the_bundle_reads_only_the_newest_failed_jobs_of_the_embedded_node() {
    let paths = test_paths("bundle-jobs");
    let running = start_test_daemon(&paths).await;
    let node_id = running.embedded_node.node_id.clone();
    for number in 0..FAILED_JOBS_WRITTEN {
        let run_id = format!("run_01JA2B3C4D5E6F7G8H9J0K1M{number:02}");
        let job_node = if number % 7 == 6 {
            OTHER_NODE_ID
        } else {
            node_id.as_str()
        };
        write_index(
            &running.server.store.index,
            IndexWrite::UpsertRun(failed_run(&run_id, job_node)),
        )
        .await
        .unwrap();
        let job = failed_job(&format!("job_01JA2B3C4D5E6F7G8H9J0K1M{number:02}"), &run_id, job_node);
        write_index(&running.server.store.index, IndexWrite::UpsertJob(job))
            .await
            .unwrap();
    }

    let reader = open_index_reader(&running.server.store.index_readers).unwrap();
    let read = list_jobs(&reader, &failed_jobs_filter(&node_id)).unwrap();
    drop(reader);
    let read_ids: Vec<&str> = read.iter().map(|job| job.job_id.as_str()).collect();
    let expected: Vec<String> = (0..FAILED_JOBS_WRITTEN)
        .rev()
        .filter(|number| number % 7 != 6)
        .take(BUNDLE_FAILED_JOBS)
        .map(|number| format!("job_01JA2B3C4D5E6F7G8H9J0K1M{number:02}"))
        .collect();
    assert_eq!(read_ids, expected);

    let target = outside_folder(&paths).join("jobs.zip");
    make_bundle(&running.server, &target).await;
    let entries = read_entries(&fs::read(&target).unwrap());
    let (_, jobs_bytes) = entries
        .iter()
        .find(|(name, _)| name == "failed-jobs/jobs.json")
        .unwrap();
    let jobs: Value = serde_json::from_slice(jobs_bytes).unwrap();
    let listed: Vec<&str> = jobs
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["job_id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, expected);

    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

fn failed_run(run_id: &str, node_id: &str) -> RunRow {
    RunRow {
        run_id: run_id.to_string(),
        kind: "train".to_string(),
        state: "failed".to_string(),
        project_id: String::new(),
        node_id: node_id.to_string(),
        parent_run_id: String::new(),
        record_hash: String::new(),
        acked_sequence: 0,
        created_unix_ms: 1,
        finished_unix_ms: Some(2),
        pinned: false,
        archive_state: "local".to_string(),
    }
}

fn failed_job(job_id: &str, run_id: &str, node_id: &str) -> JobRow {
    JobRow {
        job_id: job_id.to_string(),
        run_id: run_id.to_string(),
        node_id: node_id.to_string(),
        kind: "train".to_string(),
        state: "failed".to_string(),
        pid: None,
        process_group_id: None,
        exit_code: Some(1),
        error_code: "RRS-J1005".to_string(),
    }
}
