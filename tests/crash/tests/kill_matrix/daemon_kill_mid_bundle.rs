//! `system.bundle` cut off by kill -9 (contracts 6.7 "How it is written"; M2-20 L1 test 3): the daemon stops after
//! the `.partial` file is written and synced and before the hard link. After the kill nothing is at `path`, and a
//! retry with a new path on a restarted daemon writes a whole zip. The `.partial` file a killed daemon leaves beside
//! `path` stays (a known limit, 6.7), and the retry doesn't need it gone.

use std::fs;
use std::thread;

use rastai_formats::byte_source::SliceSource;
use rastai_formats::limits::ImportLimits;
use rastai_formats::zip::reader::list_zip_entries;
use serde_json::json;

use crate::kill_matrix::commands::{execute, execute_ok};
use crate::kill_matrix::daemon_process::DaemonProcess;
use crate::kill_matrix::scenario::Scenario;

const PAUSE_POINT: &str = "daemon.bundle.partial_written";
const COMMAND_ID: &str = "system.bundle";
const BUNDLE_FOLDER: &str = "bundles";
const PARTIAL_SUFFIX: &str = ".partial";

#[test]
#[ignore = "needs the debug rastai binary; just test-crash runs it"]
fn a_bundle_cut_off_before_its_link_leaves_nothing_at_its_path() {
    let scenario = Scenario::new("bundle");
    let folder = scenario.folder.join(BUNDLE_FOLDER);
    fs::create_dir_all(&folder).unwrap();
    let first_path = folder.join("first.zip");

    let first = DaemonProcess::start(&scenario, Some(PAUSE_POINT));
    let paths = scenario.paths.clone();
    let arguments = json!({"path": first_path.to_string_lossy()});
    // The request waits on the stopped daemon, so it is sent from a thread of its own; the kill ends it.
    let request = thread::spawn(move || execute(&paths, COMMAND_ID, &arguments, ""));
    first.wait_until_paused(&scenario);
    let partials: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(partials.len(), 1, "{partials:?}");
    assert!(
        partials[0].starts_with("first.zip.") && partials[0].ends_with(PARTIAL_SUFFIX),
        "{partials:?}"
    );
    first.kill_9();
    let cut_off = request.join().unwrap();
    assert!(
        cut_off.is_err(),
        "the command answered from a killed daemon: {cut_off:?}"
    );
    assert!(
        fs::symlink_metadata(&first_path).is_err(),
        "a file is at the path after the kill"
    );

    let second = DaemonProcess::start(&scenario, None);
    let retry_path = folder.join("retry.zip");
    let answer = execute_ok(
        &scenario.paths,
        COMMAND_ID,
        &json!({"path": retry_path.to_string_lossy()}),
    );
    let zip = fs::read(&retry_path).unwrap();
    assert_eq!(answer.result["size_bytes"], zip.len() as u64);
    let entries = list_zip_entries(&SliceSource { bytes: &zip }, &ImportLimits::default()).unwrap();
    assert_eq!(entries[0].path, "manifest.json");
    assert!(fs::symlink_metadata(&first_path).is_err());
    second.stop(&scenario);
    scenario.finish();
}
