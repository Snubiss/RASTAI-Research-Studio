//! `rastai doctor --bundle` end to end through the CLI and the real daemon (M2-20 L1 test 2; contracts 6.7, 15.4):
//! with no path the bundle lands in the working folder under its UTC name, a relative path is made absolute against
//! the working folder, the zip lists its entries and each reads back, and marker bytes planted under
//! `<config>/auth/` and `<data>/plugin-data/` are nowhere in it. Linux only, like the daemon guard.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use rastai_formats::byte_source::{SliceSource, VecSink};
use rastai_formats::limits::ImportLimits;
use rastai_formats::zip::reader::{copy_zip_entry, list_zip_entries};
use serde_json::Value;

use common::{DaemonGuard, run_rastai, run_rastai_in, test_home};

const MARKER: &[u8] = b"rastai-cli-bundle-marker-93b7e1";
const BUNDLE_PREFIX: &str = "rastai-bundle-";
const BUNDLE_EXTENSION: &str = ".zip";
const RELATIVE_NAME: &str = "named/out.zip";

fn plant_markers(home: &Path) {
    let auth = home.join("config").join("auth");
    for name in ["marker.txt", "secrets.enc"] {
        let path = auth.join(name);
        let mut bytes = fs::read(&path).unwrap_or_default();
        bytes.extend_from_slice(MARKER);
        fs::write(path, bytes).unwrap();
    }
    let plugin_data = home.join("data").join("plugin-data").join("org.example.plugin");
    fs::create_dir_all(&plugin_data).unwrap();
    fs::write(plugin_data.join("state.json"), MARKER).unwrap();
}

/// The zip's entries, each read back whole; the manifest's sizes must be theirs.
fn check_zip(path: &Path) {
    let zip = fs::read(path).unwrap();
    assert!(
        !zip.windows(MARKER.len()).any(|window| window == MARKER),
        "a marker reached {}",
        path.display()
    );
    let source = SliceSource { bytes: &zip };
    let limits = ImportLimits::default();
    let entries = list_zip_entries(&source, &limits).unwrap();
    let mut read = Vec::new();
    for entry in &entries {
        let mut sink = VecSink { bytes: Vec::new() };
        copy_zip_entry(&source, entry, &mut sink, &limits).unwrap();
        read.push((entry.path.clone(), sink.bytes));
    }
    assert_eq!(read[0].0, "manifest.json");
    let manifest: Value = serde_json::from_slice(&read[0].1).unwrap();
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
    let found: Vec<(String, u64)> = read[1..]
        .iter()
        .map(|(name, bytes)| (name.clone(), bytes.len() as u64))
        .collect();
    assert_eq!(listed, found);
    for name in [
        "versions.json",
        "settings.json",
        "hardware/hardware.json",
        "failed-jobs/jobs.json",
    ] {
        assert!(found.iter().any(|(found_name, _)| found_name == name), "{name} missing");
    }
}

fn bundles_in(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with(BUNDLE_PREFIX) && name.ends_with(BUNDLE_EXTENSION)
        })
        .collect()
}

#[test]
fn doctor_bundle_writes_a_zip_with_nothing_from_auth_or_plugin_data() {
    let home = test_home("doctor-bundle");
    let _guard = DaemonGuard { home: home.clone() };
    // The first verb starts the daemon, which makes <config>/auth/ and its files; the markers go in after.
    let status = run_rastai(&home, &["system", "status", "--json"]);
    assert_eq!(status.exit_code, 0, "{status:?}");
    plant_markers(&home);
    let working_folder = home.join("work");
    fs::create_dir_all(working_folder.join("named")).unwrap();

    let default_run = run_rastai_in(&home, &working_folder, &["doctor", "--bundle", "--json"]);
    assert_eq!(default_run.exit_code, 0, "{default_run:?}");
    let written = bundles_in(&working_folder);
    assert_eq!(written.len(), 1, "{written:?}");
    let answer: Value = serde_json::from_str(default_run.stdout.lines().next().unwrap()).unwrap();
    assert_eq!(
        answer["path"],
        fs::canonicalize(&written[0]).unwrap().to_string_lossy().as_ref()
    );
    check_zip(&written[0]);

    let named_run = run_rastai_in(&home, &working_folder, &["doctor", "--bundle", RELATIVE_NAME, "--json"]);
    assert_eq!(named_run.exit_code, 0, "{named_run:?}");
    check_zip(&working_folder.join(RELATIVE_NAME));

    // The same path again is refused: something is there now.
    let again = run_rastai_in(&home, &working_folder, &["doctor", "--bundle", RELATIVE_NAME, "--json"]);
    assert_ne!(again.exit_code, 0, "{again:?}");
    assert!(again.stdout.contains("RRS-C0002"), "{again:?}");
}
