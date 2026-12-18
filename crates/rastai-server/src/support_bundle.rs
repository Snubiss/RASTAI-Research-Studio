//! The support bundle of `system.bundle` (contracts 6.7; platform flow 1.6): what is read, how each file is opened,
//! the entries and their caps, the manifest, and how the zip reaches the user's path.
//!
//! - **An allowlist.** Only the logs of `<state>/logs/` (the current files and `BUNDLE_ROTATED_LOGS` rotated ones),
//!   `<data>/node/hardware_profile.json` and the failed runs' `stderr.log` are opened, each through
//!   `open_regular_file`; the rest are answers the daemon computes. Nothing under `<config>/auth/` or
//!   `<data>/plugin-data/` is ever named, so nothing there can be read.
//! - **One opener** (`open_regular_file`), the shape of secrets_file.rs's `read_private_file`: `symlink_metadata`
//!   must say regular file before the open (a FIFO is never opened, so the bundle never waits for a writer), the
//!   handle must say regular file after it, and on Unix its device and inode must be the ones checked. A file that
//!   fails is listed as skipped with a fixed word and the bundle goes on.
//! - **Text rules** (bundle_text.rs) run on every entry, as the entry table says.
//! - **The zip** is built in memory (`write_small_zip`), written to `<name>.<16 base32>.partial` created new with mode
//!   0600, synced, hard-linked to the name and the `.partial` removed, so the path holds the whole zip or nothing. A
//!   filesystem that refuses hard links gets the name written directly, created new, removed on any failure.

// A refusal is a `Diagnostic`, the contract type the handler returns; it is larger than clippy's default for an
// `Err`, and refusals are rare, so it is returned as it is rather than boxed (as in http/connect_json.rs).
#![allow(clippy::result_large_err)]

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use rastai_core::crockford::encode_base32;
use rastai_core::ids::{IdPrefix, id_has_prefix};
use rastai_core::paths::{
    DataPaths, HARDWARE_PROFILE_MAX_BYTES, daemon_log_path, hardware_profile_path, node_log_path, run_dir,
};
use rastai_core::proto_json::{hardware_profile_to_json, node_telemetry_to_json};
use rastai_core::random::random_bytes;
use rastai_diag::diagnostic::{Diagnostic, diagnostic, diagnostic_at};
use rastai_formats::error::FormatsError;
use rastai_formats::json::reader::read_json;
use rastai_formats::limits::ImportLimits;
use rastai_formats::zip::writer::write_small_zip;
use rastai_node::pause_points::pause_at;
use rastai_proto::node::v1::{EnvironmentInfo, GetHardwareResponse};
use rastai_store::index::runs::JobRow;
use serde_json::{Map, Value, json};

use crate::bundle_text::{CleanText, clean_characters, clean_json_entry, clean_log, clean_stderr};

/// The most the entries may hold together (contracts 6.7, 15.10).
pub const BUNDLE_MAX_BYTES: u64 = 32 * 1024 * 1024;
/// The end of each log file that is kept.
pub const BUNDLE_LOG_TAIL_BYTES: u64 = 4 * 1024 * 1024;
/// Rotated logs kept besides each current one: `daemon.1.jsonl` and `daemon.2.jsonl`.
pub const BUNDLE_ROTATED_LOGS: usize = 2;
/// The newest failed jobs whose runs' stderr is included.
pub const BUNDLE_FAILED_JOBS: usize = 10;
/// The end of a run's `stderr.log` that is read.
pub const BUNDLE_STDERR_TAIL_BYTES: u64 = 64 * 1024;
/// The kept lines of a stderr entry, as in a crash report (platform flow 11.1).
pub const CRASH_REPORT_STDERR_TAIL_LINES: usize = 50;

/// The `RASTAI_TEST_PAUSE_AT` point after the `.partial` file is written and synced and before its link (contracts
/// 15.9): the kill -9 row stops the daemon here and finds no file at the path.
pub const PAUSE_BUNDLE_PARTIAL_WRITTEN: &str = "daemon.bundle.partial_written";

const MANIFEST_FORMAT_VERSION: u64 = 1;
const MANIFEST_ABOUT: &str = "This support bundle holds log lines, hardware details, file paths (with the home folder \
written as ~, the paths in tracebacks included), host names and model names. It holds nothing from <config>/auth/ or \
plugin-data/.";
const LOGS_FOLDER: &str = "logs";
const LOG_NAMES: &[&str] = &["daemon", "node"];
const LOG_EXTENSION: &str = "jsonl";
const STDERR_FILE: &str = "stderr.log";
const JOB_STATE_FAILED: &str = "failed";

// Entry names (contracts 6.7, the entry table).
const MANIFEST_ENTRY: &str = "manifest.json";
const VERSIONS_ENTRY: &str = "versions.json";
const SETTINGS_ENTRY: &str = "settings.json";
const HARDWARE_PROFILE_ENTRY: &str = "hardware/hardware_profile.json";
const HARDWARE_ENTRY: &str = "hardware/hardware.json";
const FAILED_JOBS_ENTRY: &str = "failed-jobs/jobs.json";
const STDERR_ENTRY_FOLDER: &str = "failed-jobs";
const STDERR_ENTRY_SUFFIX: &str = ".stderr.txt";

// Sources as the manifest writes them: a file with its root as 8.1's placeholder, or the answer's command.
const STATUS_SOURCE: &str = "system.status";
const SETTINGS_SOURCE: &str = "settings.get";
const HARDWARE_SOURCE: &str = "GetHardware";
const FAILED_JOBS_SOURCE: &str = "job.list";
const STATE_ROOT: &str = "<state>";
const DATA_ROOT: &str = "<data>";

/// The `.partial` name's random part: 10 bytes are 16 base32 characters.
const PARTIAL_RANDOM_BYTES: usize = 10;
const PARTIAL_SUFFIX: &str = "partial";
#[cfg(unix)]
const BUNDLE_FILE_MODE: u32 = 0o600;

const CODE_INVALID_ARGUMENTS: &str = "RRS-C0002";
const CODE_DISK_FULL: &str = "RRS-S3002";
const CODE_WRITE_FAILED: &str = "RRS-S3005";
const PATH_ARGUMENT: &str = "/path";
const EXPECTED_ABSOLUTE: &str = "an absolute path";
const EXPECTED_FILE_NAME: &str = "a path that ends in a file name";
const EXPECTED_PARENT: &str = "a path whose folder exists";
const EXPECTED_NEW: &str = "a path where nothing exists yet";
const EXPECTED_OUTSIDE_ROOTS: &str = "a path outside Rastai's own folders";
const WRITE_FAILED_REASON: &str = "the support bundle couldn't be written";
const RANDOM_FAILED_REASON: &str = "no random name could be made for the support bundle";

/// Why a file of the allowlist isn't in the bundle: the manifest's fixed words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Missing,
    NotARegularFile,
    Symlink,
    Unreadable,
    OverTotalCap,
}

impl SkipReason {
    pub fn word(self) -> &'static str {
        match self {
            SkipReason::Missing => "missing",
            SkipReason::NotARegularFile => "not_a_regular_file",
            SkipReason::Symlink => "symlink",
            SkipReason::Unreadable => "unreadable",
            SkipReason::OverTotalCap => "over_total_cap",
        }
    }
}

/// The caps, from the constants; a test may lower them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundleLimits {
    pub max_bytes: u64,
    pub log_tail_bytes: u64,
    pub stderr_tail_bytes: u64,
    pub hardware_profile_bytes: u64,
}

impl Default for BundleLimits {
    fn default() -> Self {
        BundleLimits {
            max_bytes: BUNDLE_MAX_BYTES,
            log_tail_bytes: BUNDLE_LOG_TAIL_BYTES,
            stderr_tail_bytes: BUNDLE_STDERR_TAIL_BYTES,
            hardware_profile_bytes: HARDWARE_PROFILE_MAX_BYTES,
        }
    }
}

/// What the daemon computes for the bundle itself, and where the files are.
pub struct BundleInputs {
    pub paths: DataPaths,
    /// The user's home folder, written as `~` (rule 5); empty to replace nothing.
    pub home_folder: String,
    pub created_unix_ms: i64,
    pub app_version: String,
    pub status: Value,
    pub settings: Value,
    /// The embedded node's answer, or why there is none.
    pub hardware: Result<GetHardwareResponse, Diagnostic>,
    /// The failed jobs, newest first (`bundle_failed_jobs`).
    pub failed_jobs: Vec<JobRow>,
}

/// The zip, and every path the opener opened, in order (the test compares it with the allowlist).
#[derive(Debug, Clone)]
pub struct BuiltBundle {
    pub zip_bytes: Vec<u8>,
    pub opened: Vec<PathBuf>,
}

/// One entry and its manifest line.
struct BundleEntry {
    name: String,
    source: String,
    bytes: Vec<u8>,
    cut: bool,
    lines_dropped: u64,
}

/// One skipped source and its word.
struct Skipped {
    source: String,
    reason: SkipReason,
}

/// What reading the allowlist found so far.
#[derive(Default)]
struct Collected {
    entries: Vec<BundleEntry>,
    skipped: Vec<Skipped>,
    opened: Vec<PathBuf>,
}

/// A file's bytes as read: up to its size when opened and the entry's cap.
struct ReadBytes {
    bytes: Vec<u8>,
    cut: bool,
}

// ---- The bundle ----

/// Builds the bundle in memory: every entry of the table in order, the total cap, then the manifest first.
pub fn build_bundle(inputs: &BundleInputs, limits: &BundleLimits) -> Result<BuiltBundle, FormatsError> {
    let mut collected = Collected::default();
    let home = inputs.home_folder.as_str();
    add_json_entry(
        &mut collected,
        VERSIONS_ENTRY,
        STATUS_SOURCE,
        inputs.status.clone(),
        home,
    );
    add_json_entry(
        &mut collected,
        SETTINGS_ENTRY,
        SETTINGS_SOURCE,
        inputs.settings.clone(),
        home,
    );
    add_hardware_profile(&mut collected, &inputs.paths, limits, home);
    match &inputs.hardware {
        Ok(response) => add_json_entry(
            &mut collected,
            HARDWARE_ENTRY,
            HARDWARE_SOURCE,
            hardware_json(response),
            home,
        ),
        Err(_) => skip(&mut collected, HARDWARE_SOURCE, SkipReason::Unreadable),
    }
    add_logs(&mut collected, &inputs.paths, limits, home);
    add_json_entry(
        &mut collected,
        FAILED_JOBS_ENTRY,
        FAILED_JOBS_SOURCE,
        jobs_json(&inputs.failed_jobs),
        home,
    );
    add_stderr_entries(&mut collected, &inputs.paths, &inputs.failed_jobs, limits, home);
    leave_out_over_total_cap(&mut collected, limits.max_bytes);
    let manifest = manifest_bytes(inputs, &collected);
    let mut files = vec![(MANIFEST_ENTRY.to_string(), manifest)];
    for entry in collected.entries {
        files.push((entry.name, entry.bytes));
    }
    Ok(BuiltBundle {
        zip_bytes: write_small_zip(&files)?,
        opened: collected.opened,
    })
}

/// The jobs whose stderr goes in: the `BUNDLE_FAILED_JOBS` newest failed jobs of the embedded node with a well-formed
/// run id, newest first (ids sort by time, contracts 8.6).
pub fn bundle_failed_jobs(jobs: Vec<JobRow>, embedded_node_id: &str) -> Vec<JobRow> {
    let mut failed: Vec<JobRow> = jobs
        .into_iter()
        .filter(|job| job.state == JOB_STATE_FAILED)
        .filter(|job| job.node_id == embedded_node_id)
        .filter(|job| id_has_prefix(&job.run_id, IdPrefix::Run))
        .collect();
    failed.sort_by(|first, second| second.job_id.cmp(&first.job_id));
    failed.truncate(BUNDLE_FAILED_JOBS);
    failed
}

fn add_json_entry(collected: &mut Collected, name: &str, source: &str, value: Value, home: &str) {
    let text = clean_json_entry(value, home);
    collected.entries.push(BundleEntry {
        name: name.to_string(),
        source: source.to_string(),
        bytes: text.into_bytes(),
        cut: false,
        lines_dropped: 0,
    });
}

fn skip(collected: &mut Collected, source: &str, reason: SkipReason) {
    collected.skipped.push(Skipped {
        source: source.to_string(),
        reason,
    });
}

/// `hardware_profile.json`, parsed with `read_json` (after rule 1) and written back pretty; a file that doesn't parse
/// or is past its cap is skipped `unreadable`.
fn add_hardware_profile(collected: &mut Collected, paths: &DataPaths, limits: &BundleLimits, home: &str) {
    let path = hardware_profile_path(paths);
    let source = placeholder_source(paths, &path);
    let read = match open_regular_file(&path, None) {
        Ok(opened) => {
            collected.opened.push(path.clone());
            read_head(opened, limits.hardware_profile_bytes)
        }
        Err(reason) => return skip(collected, &source, reason),
    };
    let parsed = read.ok().filter(|read| !read.cut).and_then(|read| {
        let text = clean_characters(&read.bytes);
        read_json(text.as_bytes(), &ImportLimits::default()).ok()
    });
    match parsed {
        Some(parsed) => add_json_entry(collected, HARDWARE_PROFILE_ENTRY, &source, parsed.value, home),
        None => skip(collected, &source, SkipReason::Unreadable),
    }
}

/// The current and rotated logs, daemon first, each the end of its file from the first whole line.
fn add_logs(collected: &mut Collected, paths: &DataPaths, limits: &BundleLimits, home: &str) {
    for (log_name, current_path) in [
        (LOG_NAMES[0], daemon_log_path(paths)),
        (LOG_NAMES[1], node_log_path(paths)),
    ] {
        for rotation in 0..=BUNDLE_ROTATED_LOGS {
            let file_name = log_file_name(log_name, rotation);
            // The logger rotates beside the current file (rastai-diag's logger.rs): same folder, numbered names.
            let path = current_path.with_file_name(&file_name);
            let source = placeholder_source(paths, &path);
            let read = match open_regular_file(&path, None) {
                Ok(opened) => {
                    collected.opened.push(path.clone());
                    read_tail(opened, limits.log_tail_bytes)
                }
                Err(reason) => {
                    skip(collected, &source, reason);
                    continue;
                }
            };
            match read {
                Ok(read) => {
                    let cleaned = clean_log(&read.bytes, home);
                    push_text_entry(
                        collected,
                        format!("{LOGS_FOLDER}/{file_name}"),
                        source,
                        cleaned,
                        read.cut,
                    );
                }
                Err(reason) => skip(collected, &source, reason),
            }
        }
    }
}

/// `daemon.jsonl`, `daemon.1.jsonl`, ...
fn log_file_name(log_name: &str, rotation: usize) -> String {
    if rotation == 0 {
        return format!("{log_name}.{LOG_EXTENSION}");
    }
    format!("{log_name}.{rotation}.{LOG_EXTENSION}")
}

/// One stderr entry per run, in the jobs' order, taken once: later jobs of a run append to the same file.
fn add_stderr_entries(
    collected: &mut Collected,
    paths: &DataPaths,
    failed_jobs: &[JobRow],
    limits: &BundleLimits,
    home: &str,
) {
    let mut runs_done: Vec<&str> = Vec::new();
    for job in failed_jobs {
        // Checked again here: the run id names a folder and an entry, so only the 8.6 form may.
        if runs_done.contains(&job.run_id.as_str()) || !id_has_prefix(&job.run_id, IdPrefix::Run) {
            continue;
        }
        runs_done.push(&job.run_id);
        let folder = run_dir(paths, &job.run_id);
        let path = folder.join(STDERR_FILE);
        let source = placeholder_source(paths, &path);
        let read = match open_regular_file(&path, Some(&folder)) {
            Ok(opened) => {
                collected.opened.push(path.clone());
                read_tail(opened, limits.stderr_tail_bytes)
            }
            Err(reason) => {
                skip(collected, &source, reason);
                continue;
            }
        };
        match read {
            Ok(read) => {
                let cleaned = clean_stderr(&read.bytes, home, CRASH_REPORT_STDERR_TAIL_LINES);
                let name = format!("{STDERR_ENTRY_FOLDER}/{}{STDERR_ENTRY_SUFFIX}", job.run_id);
                push_text_entry(collected, name, source, cleaned, read.cut);
            }
            Err(reason) => skip(collected, &source, reason),
        }
    }
}

fn push_text_entry(collected: &mut Collected, name: String, source: String, cleaned: CleanText, cut: bool) {
    collected.entries.push(BundleEntry {
        name,
        source,
        bytes: cleaned.text.into_bytes(),
        cut,
        lines_dropped: cleaned.lines_dropped,
    });
}

/// When the entries pass the total cap, the oldest rotated logs go first: `node.2`, `daemon.2`, then the `.1` files.
fn leave_out_over_total_cap(collected: &mut Collected, max_bytes: u64) {
    for rotation in (1..=BUNDLE_ROTATED_LOGS).rev() {
        for log_name in LOG_NAMES.iter().rev() {
            if total_bytes(collected) <= max_bytes {
                return;
            }
            let name = format!("{LOGS_FOLDER}/{}", log_file_name(log_name, rotation));
            if let Some(position) = collected.entries.iter().position(|entry| entry.name == name) {
                let removed = collected.entries.remove(position);
                skip(collected, &removed.source, SkipReason::OverTotalCap);
            }
        }
    }
}

fn total_bytes(collected: &Collected) -> u64 {
    collected.entries.iter().map(|entry| entry.bytes.len() as u64).sum()
}

/// The file's path with its root written as 8.1's placeholder (`<state>/logs/daemon.jsonl`).
fn placeholder_source(paths: &DataPaths, path: &Path) -> String {
    for (root, placeholder) in [(&paths.state, STATE_ROOT), (&paths.data, DATA_ROOT)] {
        if let Ok(relative) = path.strip_prefix(root) {
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            return format!("{placeholder}/{}", parts.join("/"));
        }
    }
    String::new()
}

fn manifest_bytes(inputs: &BundleInputs, collected: &Collected) -> Vec<u8> {
    let entries: Vec<Value> = collected
        .entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "source": entry.source,
                "size_bytes": entry.bytes.len() as u64,
                "cut": entry.cut,
                "lines_dropped": entry.lines_dropped,
            })
        })
        .collect();
    let skipped: Vec<Value> = collected
        .skipped
        .iter()
        .map(|item| json!({"source": item.source, "reason": item.reason.word()}))
        .collect();
    let manifest = json!({
        "format_version": MANIFEST_FORMAT_VERSION,
        "created_unix_ms": inputs.created_unix_ms,
        "app_version": inputs.app_version,
        "about": MANIFEST_ABOUT,
        "entries": entries,
        "skipped": skipped,
    });
    let mut text = serde_json::to_string_pretty(&manifest).unwrap_or_default();
    text.push('\n');
    // Rule 1, the manifest's only rule: its strings are the daemon's own, so this changes nothing in practice.
    clean_characters(text.as_bytes()).into_bytes()
}

/// `failed-jobs/jobs.json`: the jobs, newest first, with the fields of the entry table.
fn jobs_json(jobs: &[JobRow]) -> Value {
    let rows: Vec<Value> = jobs
        .iter()
        .map(|job| {
            json!({
                "job_id": job.job_id,
                "run_id": job.run_id,
                "kind": job.kind,
                "state": job.state,
                "exit_code": job.exit_code,
                "error_code": job.error_code,
            })
        })
        .collect();
    Value::Array(rows)
}

/// The `GetHardware` response in the protobuf JSON mapping, with proto field names (as `hardware_profile.json`).
fn hardware_json(response: &GetHardwareResponse) -> Value {
    let mut object = Map::new();
    if let Some(hardware) = &response.hardware {
        object.insert("hardware".to_string(), hardware_profile_to_json(hardware));
    }
    if let Some(telemetry) = &response.telemetry {
        object.insert("telemetry".to_string(), node_telemetry_to_json(telemetry));
    }
    if !response.environments.is_empty() {
        let environments = response.environments.iter().map(environment_info_json).collect();
        object.insert("environments".to_string(), Value::Array(environments));
    }
    Value::Object(object)
}

/// One `EnvironmentInfo` in the protobuf JSON mapping: 64-bit numbers as strings, default values left out.
fn environment_info_json(info: &EnvironmentInfo) -> Value {
    let mut object = Map::new();
    let texts = [
        ("environment_id", &info.environment_id),
        ("lock_hash", &info.lock_hash),
        ("path", &info.path),
        ("python_version", &info.python_version),
        ("torch_version", &info.torch_version),
    ];
    for (name, text) in texts {
        if !text.is_empty() {
            object.insert(name.to_string(), Value::from(text.as_str()));
        }
    }
    for (name, number) in [
        ("size_bytes", info.size_bytes),
        ("expected_download_bytes", info.expected_download_bytes),
    ] {
        if number != 0 {
            object.insert(name.to_string(), Value::from(number.to_string()));
        }
    }
    if info.ready {
        object.insert("ready".to_string(), Value::Bool(true));
    }
    Value::Object(object)
}

// ---- Opening a file safely ----

/// Opens a file of the allowlist for reading, refusing anything but a regular file (contracts 6.7 "Opening a file
/// safely"). `run_folder`, for a `stderr.log`, must be a real folder, not a symbolic link. Gives the file and its size
/// when it was opened, which is all of it that is read.
pub fn open_regular_file(path: &Path, run_folder: Option<&Path>) -> Result<(File, u64), SkipReason> {
    if let Some(folder) = run_folder {
        check_run_folder(folder)?;
    }
    let checked = check_before_open(path)?;
    // A FIFO swapped in between the check above and this open still blocks it, and a run folder swapped for a link
    // in that window still chooses the file; both need a program of the same user (threat model assumption 1).
    let file = File::open(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => SkipReason::Missing,
        _ => SkipReason::Unreadable,
    })?;
    let size_bytes = check_opened(&file, &checked)?;
    Ok((file, size_bytes))
}

fn check_run_folder(folder: &Path) -> Result<(), SkipReason> {
    let metadata = fs::symlink_metadata(folder).map_err(missing_or_unreadable)?;
    if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
        return Err(SkipReason::Symlink);
    }
    if !metadata.is_dir() {
        return Err(SkipReason::NotARegularFile);
    }
    Ok(())
}

/// Step 1: the path itself, not what a link points at, must be a regular file.
pub(crate) fn check_before_open(path: &Path) -> Result<Metadata, SkipReason> {
    let metadata = fs::symlink_metadata(path).map_err(missing_or_unreadable)?;
    if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
        return Err(SkipReason::Symlink);
    }
    if !metadata.is_file() {
        return Err(SkipReason::NotARegularFile);
    }
    Ok(metadata)
}

/// Step 3: the open handle is a regular file, and on Unix the very file step 1 checked. Gives its size now.
pub(crate) fn check_opened(file: &File, checked: &Metadata) -> Result<u64, SkipReason> {
    let opened = file.metadata().map_err(|_| SkipReason::Unreadable)?;
    if !opened.is_file() {
        return Err(SkipReason::NotARegularFile);
    }
    if !same_file(checked, &opened) {
        return Err(SkipReason::Symlink);
    }
    Ok(opened.len())
}

#[cfg(unix)]
fn same_file(checked: &Metadata, opened: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    checked.dev() == opened.dev() && checked.ino() == opened.ino()
}

/// Windows: std's file-index API isn't stable, so there is no identity check (contracts 6.7, tier 2).
#[cfg(not(unix))]
fn same_file(_checked: &Metadata, _opened: &Metadata) -> bool {
    true
}

#[cfg(windows)]
fn is_reparse_point(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &Metadata) -> bool {
    false
}

fn missing_or_unreadable(error: io::Error) -> SkipReason {
    match error.kind() {
        ErrorKind::NotFound => SkipReason::Missing,
        _ => SkipReason::Unreadable,
    }
}

/// The start of a file, at most `cap` bytes; `cut` when the file had more when it was opened.
fn read_head((file, size): (File, u64), cap: u64) -> Result<ReadBytes, SkipReason> {
    let mut bytes = Vec::new();
    file.take(size.min(cap))
        .read_to_end(&mut bytes)
        .map_err(|_| SkipReason::Unreadable)?;
    Ok(ReadBytes { bytes, cut: size > cap })
}

/// The end of a file, at most `cap` bytes before the size it had when opened, from its first whole line to its last
/// whole line: lines appended while it is read are left out, and a file that shrinks gives what was there.
fn read_tail((mut file, size): (File, u64), cap: u64) -> Result<ReadBytes, SkipReason> {
    let start = size.saturating_sub(cap);
    file.seek(SeekFrom::Start(start)).map_err(|_| SkipReason::Unreadable)?;
    let mut bytes = Vec::new();
    file.take(size - start)
        .read_to_end(&mut bytes)
        .map_err(|_| SkipReason::Unreadable)?;
    let cut = start > 0;
    if cut {
        // The first line was cut in the middle: it starts after the first line feed.
        let first_whole = bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |at| at + 1);
        bytes.drain(..first_whole);
    }
    // A line still being written when the file was opened has no line feed yet.
    let last_whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
    bytes.truncate(last_whole);
    Ok(ReadBytes { bytes, cut })
}

// ---- The path and the write ----

/// Where the bundle goes: the canonical parent and the file name. Refused with `RRS-C0002` naming `path`: not
/// absolute; a last part that is empty, `.` or `..`; a parent that isn't an existing folder; anything already at the
/// path (a dangling link included); a parent inside one of Rastai's roots.
pub fn check_bundle_path(path_text: &str, paths: &DataPaths) -> Result<PathBuf, Diagnostic> {
    let path = Path::new(path_text);
    if !path.is_absolute() {
        return Err(invalid_path(path_text, EXPECTED_ABSOLUTE));
    }
    let last_part = path_text
        .rsplit(['/', std::path::MAIN_SEPARATOR])
        .next()
        .unwrap_or_default();
    let (Some(parent), Some(file_name)) = (path.parent(), path.file_name()) else {
        return Err(invalid_path(path_text, EXPECTED_FILE_NAME));
    };
    if last_part.is_empty() || last_part == "." || last_part == ".." {
        return Err(invalid_path(path_text, EXPECTED_FILE_NAME));
    }
    let parent_is_folder = fs::metadata(parent).map(|metadata| metadata.is_dir()).unwrap_or(false);
    if !parent_is_folder {
        return Err(invalid_path(path_text, EXPECTED_PARENT));
    }
    // symlink_metadata, so a dangling link counts as something.
    if fs::symlink_metadata(path).is_ok() {
        return Err(invalid_path(path_text, EXPECTED_NEW));
    }
    let canonical_parent = fs::canonicalize(parent).map_err(|_| invalid_path(path_text, EXPECTED_PARENT))?;
    if inside_a_root(&canonical_parent, paths) {
        return Err(invalid_path(path_text, EXPECTED_OUTSIDE_ROOTS));
    }
    Ok(canonical_parent.join(file_name))
}

/// Whether a canonical folder equals or lies under the canonical path of any root that exists.
fn inside_a_root(canonical_parent: &Path, paths: &DataPaths) -> bool {
    let roots = [&paths.config, &paths.data, &paths.state, &paths.cache, &paths.runtime];
    roots.iter().any(|root| match fs::canonicalize(root) {
        Ok(canonical_root) => starts_with_by_components(canonical_parent, &canonical_root),
        Err(_) => false,
    })
}

/// Component by component, ignoring case on macOS and Windows, whose usual filesystems ignore it.
fn starts_with_by_components(path: &Path, root: &Path) -> bool {
    let path_parts: Vec<Component> = path.components().collect();
    let root_parts: Vec<Component> = root.components().collect();
    if root_parts.len() > path_parts.len() {
        return false;
    }
    root_parts
        .iter()
        .zip(&path_parts)
        .all(|(root_part, path_part)| same_component(root_part, path_part))
}

fn same_component(first: &Component, second: &Component) -> bool {
    let first = first.as_os_str().to_string_lossy();
    let second = second.as_os_str().to_string_lossy();
    if cfg!(any(target_os = "macos", windows)) {
        return first.to_lowercase() == second.to_lowercase();
    }
    first == second
}

fn invalid_path(found: &str, expected: &str) -> Diagnostic {
    diagnostic_at(
        CODE_INVALID_ARGUMENTS,
        &[("found", found), ("expected", expected)],
        PATH_ARGUMENT,
    )
}

/// Writes the zip to `target` (from `check_bundle_path`): `.partial` first, then a hard link, so `target` holds the
/// whole zip or nothing.
pub fn write_bundle_file(target: &Path, bytes: &[u8]) -> Result<(), Diagnostic> {
    write_bundle_file_with_link(target, bytes, |from, to| fs::hard_link(from, to))
}

/// `write_bundle_file` with the link step given, so a test can stand in for a filesystem that refuses hard links.
pub fn write_bundle_file_with_link(
    target: &Path,
    bytes: &[u8],
    link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Result<(), Diagnostic> {
    let partial = partial_path(target)?;
    write_new_file(&partial, bytes)?;
    pause_at(PAUSE_BUNDLE_PARTIAL_WRITTEN);
    match link(&partial, target) {
        Ok(()) => {
            let _ = fs::remove_file(&partial);
            sync_parent(target);
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&partial);
            Err(invalid_path(&target.to_string_lossy(), EXPECTED_NEW))
        }
        // A filesystem without hard links (FAT, exFAT, many SMB mounts): the name is written directly.
        Err(_) => {
            let _ = fs::remove_file(&partial);
            write_new_file(target, bytes)?;
            sync_parent(target);
            Ok(())
        }
    }
}

/// `<name>.<16 random base32 characters>.partial` beside the target.
fn partial_path(target: &Path) -> Result<PathBuf, Diagnostic> {
    let random = random_bytes(PARTIAL_RANDOM_BYTES).map_err(|_| write_failed(RANDOM_FAILED_REASON))?;
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{PARTIAL_SUFFIX}", encode_base32(&random)));
    Ok(target.with_file_name(name))
}

/// Created new (never an existing file), mode 0600, written and synced; removed on any failure. An existing file is
/// `RRS-C0002`, a full disk `RRS-S3002`, anything else `RRS-S3005`.
fn write_new_file(path: &Path, bytes: &[u8]) -> Result<(), Diagnostic> {
    let mut file = match new_private_file(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            return Err(invalid_path(&path.to_string_lossy(), EXPECTED_NEW));
        }
        Err(error) => return Err(write_error(&error)),
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(path);
        return Err(write_error(&error));
    }
    Ok(())
}

#[cfg(unix)]
fn new_private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(BUNDLE_FILE_MODE)
        .open(path)
}

#[cfg(not(unix))]
fn new_private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// The folder is synced so the link survives a power cut; a failure here loses nothing already written.
#[cfg(unix)]
fn sync_parent(target: &Path) {
    if let Some(folder) = target.parent() {
        let _ = File::open(folder).and_then(|opened| opened.sync_all());
    }
}

#[cfg(not(unix))]
fn sync_parent(_target: &Path) {}

fn write_error(error: &io::Error) -> Diagnostic {
    if error.kind() == ErrorKind::StorageFull {
        return diagnostic(CODE_DISK_FULL, &[("reason", WRITE_FAILED_REASON)]);
    }
    write_failed(WRITE_FAILED_REASON)
}

fn write_failed(reason: &str) -> Diagnostic {
    diagnostic(CODE_WRITE_FAILED, &[("reason", reason)])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::{Duration, Instant};

    use rastai_formats::byte_source::{SliceSource, VecSink};
    use rastai_formats::zip::reader::{copy_zip_entry, list_zip_entries};
    use rastai_proto::common::v1::HardwareProfile;

    use super::*;

    const NODE_ID: &str = "node_01JA2B3C4D5E6F7G8H9J0K1M2N";
    const OTHER_NODE_ID: &str = "node_01JA2B3C4D5E6F7G8H9J0K1M2P";
    const RUN_A: &str = "run_01JA2B3C4D5E6F7G8H9J0K1M2A";
    const RUN_B: &str = "run_01JA2B3C4D5E6F7G8H9J0K1M2B";
    const FIXED_TIME_MS: i64 = 1_800_000_000_000;
    /// The FIFO case must not wait for a writer; this is far above what a refusal takes.
    const FIFO_WAIT_LIMIT: Duration = Duration::from_secs(5);

    fn test_paths(test_name: &str) -> DataPaths {
        let root = std::env::temp_dir().join(format!("rastai-bundle-{test_name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = DataPaths {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
            state: root.join("state"),
            runtime: root.join("runtime"),
        };
        for folder in [&paths.config, &paths.data, &paths.cache, &paths.state, &paths.runtime] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::create_dir_all(root.join("outside")).unwrap();
        paths
    }

    fn test_root(paths: &DataPaths) -> PathBuf {
        paths.config.parent().unwrap().to_path_buf()
    }

    fn remove_root(paths: &DataPaths) {
        let _ = fs::remove_dir_all(test_root(paths));
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn job(job_id: &str, run_id: &str, node_id: &str, state: &str) -> JobRow {
        JobRow {
            job_id: job_id.to_string(),
            run_id: run_id.to_string(),
            node_id: node_id.to_string(),
            kind: "train".to_string(),
            state: state.to_string(),
            pid: None,
            process_group_id: None,
            exit_code: Some(1),
            error_code: "RRS-J1005".to_string(),
        }
    }

    fn inputs(paths: &DataPaths, failed_jobs: Vec<JobRow>) -> BundleInputs {
        BundleInputs {
            paths: paths.clone(),
            home_folder: "/home/someone".to_string(),
            created_unix_ms: FIXED_TIME_MS,
            app_version: "0.2.0".to_string(),
            status: json!({"app_version": "0.2.0", "nodes": []}),
            settings: json!({"values": {"ui": {"theme": "dark"}, "api_token": "abc"}}),
            hardware: Ok(GetHardwareResponse {
                hardware: Some(HardwareProfile::default()),
                ..GetHardwareResponse::default()
            }),
            failed_jobs,
        }
    }

    fn entry_names(zip: &[u8]) -> Vec<String> {
        list_zip_entries(&SliceSource { bytes: zip }, &ImportLimits::default())
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect()
    }

    // ---- The opener ----

    #[test]
    fn a_regular_file_opens_and_the_rest_are_skipped_with_their_word() {
        let paths = test_paths("opener");
        let root = test_root(&paths);
        let file = root.join("file.txt");
        write_file(&file, b"line\n");
        assert!(open_regular_file(&file, None).is_ok());
        assert_eq!(
            open_regular_file(&root.join("missing"), None).unwrap_err(),
            SkipReason::Missing
        );
        assert_eq!(
            open_regular_file(&root.join("outside"), None).unwrap_err(),
            SkipReason::NotARegularFile
        );
        #[cfg(unix)]
        {
            let link = root.join("link.txt");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert_eq!(open_regular_file(&link, None).unwrap_err(), SkipReason::Symlink);
        }
        remove_root(&paths);
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_is_refused_without_waiting_for_a_writer() {
        let paths = test_paths("fifo");
        let fifo = paths.state.join(LOGS_FOLDER).join("daemon.jsonl");
        fs::create_dir_all(fifo.parent().unwrap()).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(made.success());
        let started = Instant::now();
        assert_eq!(open_regular_file(&fifo, None).unwrap_err(), SkipReason::NotARegularFile);
        // Through the whole bundle too: the log is listed as skipped and nothing waits.
        let built = build_bundle(&inputs(&paths, Vec::new()), &BundleLimits::default()).unwrap();
        assert!(started.elapsed() < FIFO_WAIT_LIMIT);
        assert!(!built.opened.contains(&fifo));
        assert!(!entry_names(&built.zip_bytes).contains(&"logs/daemon.jsonl".to_string()));
        remove_root(&paths);
    }

    #[cfg(unix)]
    #[test]
    fn a_run_folder_that_is_a_link_is_refused() {
        let paths = test_paths("run-link");
        let real_folder = test_root(&paths).join("outside").join("real-run");
        write_file(&real_folder.join(STDERR_FILE), b"Traceback (most recent call last):\n");
        let run_folder = run_dir(&paths, RUN_A);
        fs::create_dir_all(run_folder.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real_folder, &run_folder).unwrap();
        let refused = open_regular_file(&run_folder.join(STDERR_FILE), Some(&run_folder));
        assert_eq!(refused.unwrap_err(), SkipReason::Symlink);
        remove_root(&paths);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_swapped_between_the_check_and_the_open_is_refused() {
        let paths = test_paths("swap");
        let root = test_root(&paths);
        let checked_path = root.join("checked.txt");
        let other_path = root.join("other.txt");
        write_file(&checked_path, b"checked\n");
        write_file(&other_path, b"other\n");
        let checked = check_before_open(&checked_path).unwrap();
        // The swap: what is opened isn't the file that was checked.
        let opened = File::open(&other_path).unwrap();
        assert_eq!(check_opened(&opened, &checked).unwrap_err(), SkipReason::Symlink);
        let same = File::open(&checked_path).unwrap();
        assert!(check_opened(&same, &checked).is_ok());
        remove_root(&paths);
    }

    // ---- Reading ----

    #[test]
    fn a_file_that_grows_while_it_is_read_is_cut_at_its_size_when_opened() {
        let paths = test_paths("grows");
        let path = test_root(&paths).join("growing.jsonl");
        write_file(&path, b"{\"a\":1}\n{\"b\":2}\n{\"half\":");
        let opened = open_regular_file(&path, None).unwrap();
        let mut appender = OpenOptions::new().append(true).open(&path).unwrap();
        appender.write_all(b"3}\n{\"c\":4}\n").unwrap();
        let read = read_tail(opened, 1024).unwrap();
        // The line being written when the file was opened is left out, and so is what came after.
        assert_eq!(read.bytes, b"{\"a\":1}\n{\"b\":2}\n");
        assert!(!read.cut);
        remove_root(&paths);
    }

    #[test]
    fn a_tail_past_its_cap_starts_at_the_first_whole_line() {
        let paths = test_paths("tail-cap");
        let path = test_root(&paths).join("log.jsonl");
        write_file(&path, b"first line\nsecond\nthird\n");
        let read = read_tail(open_regular_file(&path, None).unwrap(), 10).unwrap();
        assert_eq!(read.bytes, b"third\n");
        assert!(read.cut);
        let head = read_head(open_regular_file(&path, None).unwrap(), 5).unwrap();
        assert_eq!(head.bytes, b"first");
        assert!(head.cut);
        remove_root(&paths);
    }

    // ---- The path rules ----

    #[test]
    fn the_path_rules_refuse_with_c0002_naming_path() {
        let paths = test_paths("path-rules");
        let root = test_root(&paths);
        let outside = root.join("outside");
        write_file(&outside.join("taken.zip"), b"x");
        let mut refused = vec![
            "relative.zip".to_string(),
            format!("{}/", outside.display()),
            format!("{}/.", outside.display()),
            format!("{}/..", outside.display()),
            format!("{}/no-such-folder/b.zip", outside.display()),
            format!("{}/taken.zip", outside.display()),
            format!("{}/b.zip", paths.data.display()),
            format!("{}/b.zip", paths.state.display()),
            format!("{}/b.zip", paths.config.join("auth").display()),
        ];
        fs::create_dir_all(paths.config.join("auth")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("nowhere"), outside.join("dangling.zip")).unwrap();
            refused.push(format!("{}/dangling.zip", outside.display()));
            // A link in the parent can't lead the file into a root.
            std::os::unix::fs::symlink(&paths.data, outside.join("into-data")).unwrap();
            refused.push(format!("{}/into-data/b.zip", outside.display()));
        }
        for path_text in &refused {
            let refusal = check_bundle_path(path_text, &paths).unwrap_err();
            assert_eq!(refusal.code, CODE_INVALID_ARGUMENTS, "{path_text}");
            assert_eq!(refusal.path, PATH_ARGUMENT, "{path_text}");
        }
        let accepted = check_bundle_path(&format!("{}/bundle.zip", outside.display()), &paths).unwrap();
        assert_eq!(accepted, fs::canonicalize(&outside).unwrap().join("bundle.zip"));
        remove_root(&paths);
    }

    // ---- The write ----

    #[test]
    fn the_zip_is_written_whole_with_mode_0600_and_no_partial_left() {
        let paths = test_paths("write");
        let outside = fs::canonicalize(test_root(&paths).join("outside")).unwrap();
        let target = outside.join("bundle.zip");
        write_bundle_file(&target, b"zip bytes").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"zip bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&target).unwrap().permissions().mode() & 0o777,
                BUNDLE_FILE_MODE
            );
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        remove_root(&paths);
    }

    #[test]
    fn the_partial_file_is_whole_before_the_link_and_the_name_is_free_until_then() {
        let paths = test_paths("link-order");
        let outside = fs::canonicalize(test_root(&paths).join("outside")).unwrap();
        let target = outside.join("bundle.zip");
        let checked_target = target.clone();
        write_bundle_file_with_link(&target, b"all the bytes", |from, to| {
            assert_eq!(to, checked_target.as_path());
            assert!(fs::symlink_metadata(to).is_err(), "the name existed before the link");
            assert_eq!(fs::read(from).unwrap(), b"all the bytes");
            let name = from.file_name().unwrap().to_string_lossy().into_owned();
            let random = name
                .strip_prefix("bundle.zip.")
                .unwrap()
                .strip_suffix(".partial")
                .unwrap();
            assert_eq!(random.len(), 16);
            fs::hard_link(from, to)
        })
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"all the bytes");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        remove_root(&paths);
    }

    #[test]
    fn without_hard_links_the_name_is_written_directly() {
        let paths = test_paths("no-links");
        let outside = fs::canonicalize(test_root(&paths).join("outside")).unwrap();
        let target = outside.join("bundle.zip");
        let refuse = |_: &Path, _: &Path| -> io::Result<()> {
            Err(io::Error::new(ErrorKind::Unsupported, "no hard links here"))
        };
        write_bundle_file_with_link(&target, b"zip bytes", refuse).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"zip bytes");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        remove_root(&paths);
    }

    #[test]
    fn a_name_taken_before_the_link_is_c0002_and_the_partial_goes() {
        let paths = test_paths("taken");
        let outside = fs::canonicalize(test_root(&paths).join("outside")).unwrap();
        let target = outside.join("bundle.zip");
        let taken = |_: &Path, to: &Path| -> io::Result<()> {
            fs::write(to, b"someone else's").unwrap();
            Err(io::Error::new(ErrorKind::AlreadyExists, "exists"))
        };
        let refusal = write_bundle_file_with_link(&target, b"zip bytes", taken).unwrap_err();
        assert_eq!(refusal.code, CODE_INVALID_ARGUMENTS);
        assert_eq!(fs::read(&target).unwrap(), b"someone else's");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        remove_root(&paths);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_s3005() {
        let paths = test_paths("unwritable");
        let target = test_root(&paths).join("outside").join("gone").join("bundle.zip");
        let failure = write_bundle_file(&target, b"zip bytes").unwrap_err();
        assert_eq!(failure.code, CODE_WRITE_FAILED);
        assert!(!failure.message.contains("gone"));
        remove_root(&paths);
    }

    // ---- The bundle ----

    #[test]
    fn the_same_inputs_give_the_same_bytes() {
        let paths = test_paths("stable");
        write_file(&daemon_log_path(&paths), b"{\"level\":\"info\",\"msg\":\"started\"}\n");
        write_file(&hardware_profile_path(&paths), b"{\"cpu_name\": \"x\"}");
        let jobs = vec![job("job_01JA2B3C4D5E6F7G8H9J0K1M2Q", RUN_A, NODE_ID, "failed")];
        write_file(
            &run_dir(&paths, RUN_A).join(STDERR_FILE),
            b"Traceback (most recent call last):\nValueError: x\n",
        );
        let first = build_bundle(&inputs(&paths, jobs.clone()), &BundleLimits::default()).unwrap();
        let second = build_bundle(&inputs(&paths, jobs), &BundleLimits::default()).unwrap();
        assert_eq!(first.zip_bytes, second.zip_bytes);
        assert_eq!(
            entry_names(&first.zip_bytes),
            [
                MANIFEST_ENTRY,
                VERSIONS_ENTRY,
                SETTINGS_ENTRY,
                HARDWARE_PROFILE_ENTRY,
                HARDWARE_ENTRY,
                "logs/daemon.jsonl",
                FAILED_JOBS_ENTRY,
                "failed-jobs/run_01JA2B3C4D5E6F7G8H9J0K1M2A.stderr.txt",
            ]
        );
        remove_root(&paths);
    }

    #[test]
    fn past_the_total_cap_the_oldest_rotated_logs_go_first() {
        let paths = test_paths("total-cap");
        let line = format!("{{\"msg\":\"{}\"}}\n", "x".repeat(90));
        let log_bytes = line.repeat(10);
        for name in ["daemon", "node"] {
            for rotation in 0..=BUNDLE_ROTATED_LOGS {
                let path = paths.state.join(LOGS_FOLDER).join(log_file_name(name, rotation));
                write_file(&path, log_bytes.as_bytes());
            }
        }
        let small = BundleLimits {
            max_bytes: 4_000,
            ..BundleLimits::default()
        };
        let built = build_bundle(&inputs(&paths, Vec::new()), &small).unwrap();
        let names = entry_names(&built.zip_bytes);
        // Six logs of about 1 KiB each and the small JSON entries: node.2, daemon.2 and node.1 must go.
        for gone in ["logs/node.2.jsonl", "logs/daemon.2.jsonl", "logs/node.1.jsonl"] {
            assert!(!names.contains(&gone.to_string()), "{gone}");
        }
        for kept in ["logs/daemon.1.jsonl", "logs/daemon.jsonl", "logs/node.jsonl"] {
            assert!(names.contains(&kept.to_string()), "{kept}");
        }
        let manifest = manifest_of(&built.zip_bytes);
        let skipped: Vec<&str> = manifest["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["reason"] == "over_total_cap")
            .map(|item| item["source"].as_str().unwrap())
            .collect();
        assert_eq!(
            skipped,
            [
                "<state>/logs/node.2.jsonl",
                "<state>/logs/daemon.2.jsonl",
                "<state>/logs/node.1.jsonl"
            ]
        );
        remove_root(&paths);
    }

    #[test]
    fn each_cap_cuts_its_entry_and_the_manifest_says_so() {
        let paths = test_paths("entry-caps");
        let line = "{\"msg\":\"0123456789\"}\n";
        write_file(&daemon_log_path(&paths), line.repeat(100).as_bytes());
        write_file(
            &hardware_profile_path(&paths),
            format!("{{\"cpu_name\": \"{}\"}}", "x".repeat(200)).as_bytes(),
        );
        let stderr = "Traceback (most recent call last):\n".repeat(100);
        write_file(&run_dir(&paths, RUN_A).join(STDERR_FILE), stderr.as_bytes());
        let jobs = vec![job("job_01JA2B3C4D5E6F7G8H9J0K1M2Q", RUN_A, NODE_ID, "failed")];
        let small = BundleLimits {
            log_tail_bytes: 100,
            stderr_tail_bytes: 200,
            hardware_profile_bytes: 100,
            ..BundleLimits::default()
        };
        let built = build_bundle(&inputs(&paths, jobs), &small).unwrap();
        let manifest = manifest_of(&built.zip_bytes);
        let entry = |name: &str| {
            manifest["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["name"] == name)
                .unwrap()
                .clone()
        };
        let log = entry("logs/daemon.jsonl");
        assert_eq!(log["cut"], true);
        assert!(log["size_bytes"].as_u64().unwrap() <= 100);
        let stderr_entry = entry("failed-jobs/run_01JA2B3C4D5E6F7G8H9J0K1M2A.stderr.txt");
        assert_eq!(stderr_entry["cut"], true);
        assert!(stderr_entry["size_bytes"].as_u64().unwrap() <= 200);
        // The profile past its cap can't be parsed whole: skipped, never cut.
        let skipped = manifest["skipped"].as_array().unwrap();
        assert!(
            skipped
                .iter()
                .any(|item| item["source"] == "<data>/node/hardware_profile.json" && item["reason"] == "unreadable")
        );
        remove_root(&paths);
    }

    #[test]
    fn only_the_allowlists_files_are_opened() {
        let paths = test_paths("allowlist");
        write_file(&daemon_log_path(&paths), b"{}\n");
        write_file(&node_log_path(&paths).with_file_name("node.1.jsonl"), b"{}\n");
        write_file(&hardware_profile_path(&paths), b"{}");
        write_file(&run_dir(&paths, RUN_A).join(STDERR_FILE), b"x\n");
        write_file(&run_dir(&paths, RUN_B).join(STDERR_FILE), b"x\n");
        write_file(&paths.config.join("auth").join("owner.token"), b"never");
        write_file(&paths.state.join(LOGS_FOLDER).join("daemon.3.jsonl"), b"{}\n");
        let jobs = vec![
            job("job_01JA2B3C4D5E6F7G8H9J0K1M2Q", RUN_A, NODE_ID, "failed"),
            job("job_01JA2B3C4D5E6F7G8H9J0K1M2R", RUN_B, OTHER_NODE_ID, "failed"),
        ];
        let failed = bundle_failed_jobs(jobs, NODE_ID);
        let built = build_bundle(&inputs(&paths, failed), &BundleLimits::default()).unwrap();
        assert_eq!(
            built.opened,
            [
                hardware_profile_path(&paths),
                daemon_log_path(&paths),
                node_log_path(&paths).with_file_name("node.1.jsonl"),
                run_dir(&paths, RUN_A).join(STDERR_FILE),
            ]
        );
        remove_root(&paths);
    }

    #[test]
    fn the_failed_jobs_are_the_newest_ten_failed_on_the_embedded_node_with_a_run_id() {
        let mut jobs = Vec::new();
        for number in 0..12 {
            let job_id = format!("job_01JA2B3C4D5E6F7G8H9J0K1M{number:02}");
            jobs.push(job(&job_id, RUN_A, NODE_ID, "failed"));
        }
        jobs.push(job("job_01JA2B3C4D5E6F7G8H9J0K1MZZ", RUN_A, NODE_ID, "completed"));
        jobs.push(job("job_01JA2B3C4D5E6F7G8H9J0K1MZY", RUN_A, OTHER_NODE_ID, "failed"));
        jobs.push(job(
            "job_01JA2B3C4D5E6F7G8H9J0K1MZX",
            "run_../../etc",
            NODE_ID,
            "failed",
        ));
        let chosen = bundle_failed_jobs(jobs, NODE_ID);
        let ids: Vec<&str> = chosen.iter().map(|job| job.job_id.as_str()).collect();
        let expected: Vec<String> = (2..12)
            .rev()
            .map(|number| format!("job_01JA2B3C4D5E6F7G8H9J0K1M{number:02}"))
            .collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn the_settings_entry_redacts_secret_fields_and_a_node_failure_is_skipped() {
        let paths = test_paths("settings-entry");
        let mut bundle_inputs = inputs(&paths, Vec::new());
        bundle_inputs.hardware = Err(diagnostic("RRS-N0008", &[]));
        let built = build_bundle(&bundle_inputs, &BundleLimits::default()).unwrap();
        let settings = entry_text(&built.zip_bytes, SETTINGS_ENTRY);
        assert!(settings.contains("\"api_token\": \"<redacted>\""));
        assert!(!settings.contains("abc"));
        let manifest = manifest_of(&built.zip_bytes);
        assert!(
            manifest["skipped"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["source"] == HARDWARE_SOURCE && item["reason"] == "unreadable")
        );
        assert_eq!(manifest["created_unix_ms"], FIXED_TIME_MS);
        assert_eq!(manifest["about"], MANIFEST_ABOUT);
        remove_root(&paths);
    }

    fn entry_text(zip: &[u8], name: &str) -> String {
        let source = SliceSource { bytes: zip };
        let limits = ImportLimits::default();
        let entries = list_zip_entries(&source, &limits).unwrap();
        let entry = entries.iter().find(|entry| entry.path == name).unwrap();
        let mut sink = VecSink { bytes: Vec::new() };
        copy_zip_entry(&source, entry, &mut sink, &limits).unwrap();
        String::from_utf8(sink.bytes).unwrap()
    }

    fn manifest_of(zip: &[u8]) -> Value {
        serde_json::from_str(&entry_text(zip, MANIFEST_ENTRY)).unwrap()
    }
}
