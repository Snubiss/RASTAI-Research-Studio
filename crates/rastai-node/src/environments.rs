//! uv environments (layout: rust-node-gateway-proto.md section 7.6; platform flow 1.3; designer flow C4; contracts
//! 4.4 `EnsureEnvironment`). The node is the only process that runs uv, and only here.
//!
//! - **Which environment.** `pick_environment_id` reads the hardware profile: NVIDIA with compute capability 7.5 or
//!   newer and driver 580 or newer is `cuda13`; older NVIDIA (or an older driver) is `cuda126`; AMD with a gfx target
//!   that `environments.json` lists is `rocm`; anything else is `cpu`, with the reason (`RRS-H4004` for an AMD chip
//!   ROCm doesn't support, such as the Ryzen iGPU's gfx1036). ROCm is never forced: no `HSA_OVERRIDE_GFX_VERSION`.
//! - **The bundle.** The environment projects (`envs/environments.json`, `envs/<id>/pyproject.toml` and `uv.lock`)
//!   and `uv` sit beside the node's executable (contracts 8.1 `<data>/bin/`). uv may also come from `PATH`; either way
//!   its SHA-256 must be the one `deps/engines/uv.json` pins for this build target (`RRS-H2001`).
//! - **The sync.** `uv sync --frozen --no-dev --project <envs>/<id>` into `<data>/envs/<id>-<lock_hash12>/`, with a
//!   fixed argument list and an environment built from an allowlist plus the variables of layout 7.6. The disk check
//!   (`RRS-S3001`) comes before uv starts. uv runs in its own process group; the group is killed when the caller
//!   drops the call, and a sync record (contracts 8.1) lets the next ensure kill a uv a killed node left running.
//! - **The check and the marker.** `<env>/bin/python -I -m rastai_worker check` prints one JSON line, read strictly
//!   (`RRS-H2003`). Only then is `.rastai-ready` written, last and atomically: a temporary file, synced, renamed, and
//!   the folder synced. A folder without a marker holding this lock hash is never used: the next ensure deletes it
//!   and syncs again from the warm uv cache (kill -9 row 5).
//! - **Untrusted text.** uv's stderr and the check's output are untrusted: lines are read with a length cap, cut to
//!   printable characters before they reach a progress message or a diagnostic, and the check line must have exactly
//!   its keys. `check_environment_output` is the fuzz target's entry (ADR-0037).
//! - **Which folder runs an id's jobs** (M2-19, contracts 4.4): the uv folder of the bundle's current lock when its
//!   marker holds that lock, else a developer-named folder (the first by name), else none (`environment_folder`).
//!   `GetHardware` lists exactly that folder per id, or the id `ready` false with its lock and expected download
//!   (`list_environments`). A uv-shaped folder of any other lock is never used and never listed.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rastai_core::paths::{
    DataPaths, environment_dir, environment_sync_record_path, environments_dir, python_dir, uv_cache_dir,
};
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_formats::hashing::hash_bytes;
use rastai_proto::common::v1::{GpuInfo, HardwareProfile};
use rastai_proto::node::v1::{EnsureEnvironmentRequest, EnvironmentInfo, EnvironmentProgress};
use rastai_store::disk_space::check_free_space;
use rastai_store::error::StoreError;
use rastai_transport::http_client::Sha256;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::error::NodeError;
use crate::jobs::signals::{
    GroupSignal, ProcessIdentity, is_running_process, leads_own_group, own_process_group, read_process_identity,
    signal_name, signal_process_group,
};
use crate::jobs::spawn::environment_python;
use crate::jobs::supervisor::JobEnvironment;
use crate::node::{NodeState, current_hardware};

// ---- Environment ids and hardware rules (layout 7.6) ----

pub const CPU_ENVIRONMENT: &str = "cpu";
pub const CUDA13_ENVIRONMENT: &str = "cuda13";
pub const CUDA126_ENVIRONMENT: &str = "cuda126";
pub const ROCM_ENVIRONMENT: &str = "rocm";
const NVIDIA_VENDOR: &str = "nvidia";
const AMD_VENDOR: &str = "amd";
/// cuda13 needs compute capability 7.5 (Turing) or newer; Maxwell, Pascal and Volta take cuda126.
const CUDA13_MIN_COMPUTE_CAPABILITY: (u32, u32) = (7, 5);
/// cuda13 needs NVIDIA driver 580 or newer (§22); an older driver takes cuda126 with RRS-H4001.
const CUDA13_MIN_DRIVER_MAJOR: u32 = 580;
const NVIDIA_ARCHITECTURE_PREFIX: &str = "sm_";
/// What a reason names for a GPU whose architecture detection couldn't read.
const UNKNOWN_ARCHITECTURE: &str = "unknown";
/// What RRS-H4001 names for a driver version detection couldn't read.
const UNKNOWN_DRIVER: &str = "version unknown";
const CODE_NO_USABLE_GPU: &str = "RRS-H0001";
const CODE_DRIVER_TOO_OLD: &str = "RRS-H4001";
const CODE_ARCHITECTURE_UNSUPPORTED: &str = "RRS-H4004";

// ---- The bundle ----

/// The bundle's folder of environment projects, beside the node's executable (contracts 8.1 `<data>/bin/`).
const BUNDLE_ENVIRONMENTS_FOLDER: &str = "envs";
pub const ENVIRONMENTS_CATALOG_FILE: &str = "environments.json";
const PROJECT_FILE: &str = "pyproject.toml";
const LOCK_FILE: &str = "uv.lock";
#[cfg(windows)]
const UV_PROGRAM: &str = "uv.exe";
#[cfg(not(windows))]
const UV_PROGRAM: &str = "uv";
/// The pinned uv, compiled in: the node runs only the binary this build ships with (contracts 15.8).
const UV_PINS: &str = include_str!("../../../deps/engines/uv.json");
const PATH_VARIABLE: &str = "PATH";
/// uv's SHA-256 is read in pieces this size, so a large binary never sits in memory whole.
const HASH_READ_BYTES: usize = 1024 * 1024;
/// How long the environment check may take: importing a CUDA torch the first time can take a while.
pub const CHECK_TIMEOUT_SECONDS: u64 = 300;

// ---- Folders, files and their formats ----

pub const READY_MARKER_FILE: &str = ".rastai-ready";
const READY_MARKER_TEMPORARY_FILE: &str = ".rastai-ready.tmp";
const SYNC_RECORD_TEMPORARY_EXTENSION: &str = "json.tmp";
const FILE_FORMAT_VERSION: u32 = 1;
/// The marker and the sync record are a few hundred bytes; anything larger isn't one of ours.
const SMALL_FILE_MAX_BYTES: u64 = 4096;
const LOCK_HASH_PREFIX: &str = "blake3:";
const LOCK_HASH_HEX_LENGTH: usize = 64;
const LOCK_HASH12_LENGTH: usize = 12;
/// An environment id becomes part of a folder name: lowercase letters, digits, `_` and `-`, starting with a letter or
/// digit, never a path.
const ENVIRONMENT_ID_MAX_LENGTH: usize = 64;
const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// How long a leftover uv gets to go after its group is killed, and how often the node looks.
const LEFTOVER_SYNC_WAIT: Duration = Duration::from_secs(10);
const LEFTOVER_SYNC_POLL: Duration = Duration::from_millis(20);

// ---- uv's variables (layout 7.6) ----

/// The only variables of the node's own environment uv and the check are given: what finding programs, the home
/// folder, the locale, temporary files, a proxy and the system's certificates need. Never a `UV_*` of the user's
/// (`UV_NO_CONFIG` keeps their config files out too) and never `HSA_OVERRIDE_GFX_VERSION`.
const COPIED_VARIABLES: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "LC_ALL",
    "TZ",
    "TMPDIR",
    "SYSTEMROOT",
    "USERPROFILE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];
const COPIED_VARIABLE_PREFIX: &str = "XDG_";
const PYTHON_VERSION: &str = "3.12";
/// Only a Python uv installed itself into `<data>/python`: never a system 3.12 found on `PATH`, whose build and
/// patch level the node doesn't control (the M2-16 experiment: without it uv used `/usr/bin/python3.12`).
const PYTHON_PREFERENCE: &str = "only-managed";
const ON: &str = "1";
const UV_ARGUMENTS: &[&str] = &["sync", "--frozen", "--no-dev", "--project"];
const CHECK_ARGUMENTS: &[&str] = &["-I", "-m", "rastai_worker", "check"];

// ---- Progress and uv's output ----

pub const STATE_RESOLVING: &str = "resolving";
pub const STATE_DOWNLOADING: &str = "downloading";
pub const STATE_INSTALLING: &str = "installing";
pub const STATE_VERIFYING: &str = "verifying";
pub const STATE_READY: &str = "ready";
/// The first word of each uv line and the step it belongs to. Lines without one keep the step that was.
const UV_LINE_STEPS: &[(&str, &str)] = &[
    ("Using", STATE_RESOLVING),
    ("Creating", STATE_RESOLVING),
    ("Resolved", STATE_RESOLVING),
    ("Audited", STATE_RESOLVING),
    ("Checked", STATE_RESOLVING),
    ("Downloading", STATE_DOWNLOADING),
    ("Downloaded", STATE_DOWNLOADING),
    ("Building", STATE_DOWNLOADING),
    ("Built", STATE_DOWNLOADING),
    ("Prepared", STATE_DOWNLOADING),
    ("Installing", STATE_INSTALLING),
    ("Installed", STATE_INSTALLING),
    ("Uninstalled", STATE_INSTALLING),
    ("+", STATE_INSTALLING),
    ("-", STATE_INSTALLING),
    ("~", STATE_INSTALLING),
];
/// A uv line longer than this is cut; the rest of it is read and dropped.
pub const UV_LINE_MAX_BYTES: usize = 4096;
/// The most characters of untrusted text a progress message or a diagnostic carries.
pub const MESSAGE_MAX_CHARACTERS: usize = 200;
/// How many of uv's last lines the node keeps to say why a sync failed.
const UV_TAIL_LINES: usize = 20;
/// What uv prints for the failures that have codes of their own (platform flow 1.3), lowercased.
const HASH_MISMATCH_TEXT: &str = "hash mismatch";
const DISK_FULL_TEXT: &str = "no space left on device";
const PLATFORM_TEXTS: &[&str] = &[
    "wheel for the current platform",
    "no wheels with a matching platform tag",
    "not compatible with the current platform",
];
const UNKNOWN_PACKAGE: &str = "unknown";
const BACKTICK: char = '`';
const ESCAPE: char = '\u{1b}';
/// Invisible format characters (Unicode category Cf) that change how the text around them is shown: zero-width
/// characters, the Arabic letter mark, bidi embeddings, overrides and isolates, and the byte-order mark. A progress
/// message drops them, so uv's output can't reorder or hide what a user reads.
const HIDDEN_CHARACTER_RANGES: &[(char, char)] = &[
    ('\u{00AD}', '\u{00AD}'),
    ('\u{061C}', '\u{061C}'),
    ('\u{180E}', '\u{180E}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{202A}', '\u{202E}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206F}'),
    ('\u{FEFF}', '\u{FEFF}'),
];
/// The progress message of an ensure that waits for another ensure of the same folder.
const WAITING_MESSAGE: &str = "waiting for another ensure of this environment";

// ---- The check line (contracts 15.2) ----

/// The check's stdout is one line of a few hundred bytes; more is read and dropped.
pub const CHECK_OUTPUT_MAX_BYTES: usize = 64 * 1024;
const CHECK_TEXT_MAX_CHARACTERS: usize = 200;
const CHECK_MAX_DEVICES: usize = 64;
const CHECK_BACKEND_CPU: &str = "cpu";
const CHECK_BACKEND_CUDA: &str = "cuda";
const CHECK_BACKEND_ROCM: &str = "rocm";
const CHECK_PYTHON_PREFIX: &str = "3.12.";
/// The command a plugin environment's refusal names until plugin environments land (M8).
const ENSURE_ENVIRONMENT_COMMAND: &str = "system.env.install";
/// How many readers `check_environment_output` picks from with its first byte.
const ENVIRONMENT_OUTPUT_READERS: u8 = 3;

/// The environment the hardware selects, and why when it isn't the obvious one (shown by `rastai doctor`).
#[derive(Debug, Clone, PartialEq)]
pub struct EnvironmentChoice {
    pub environment_id: String,
    pub reasons: Vec<Diagnostic>,
    /// Each detected GPU this environment can't use, with its `RRS-H4004` (also among `reasons`): the node gives each
    /// one a verdict of its own, `usable` false (contracts 4.4, "How the result is used").
    pub unsupported_gpus: Vec<UnsupportedGpu>,
}

/// A detected GPU the picked environment can't use. Indices count per vendor (an NVIDIA 0 and an AMD 0 can both be
/// there), so the vendor goes with the index.
#[derive(Debug, Clone, PartialEq)]
pub struct UnsupportedGpu {
    pub gpu_index: u32,
    pub vendor: String,
    pub reason: Diagnostic,
}

/// Where the node finds the bundle and how long the check may take. `production_environment_options` gives the
/// product's; tests point it at their own projects and a stand-in uv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentOptions {
    /// The bundle's `envs/`: `environments.json` and one project folder per environment.
    pub projects_folder: PathBuf,
    /// Where uv is looked for, in order; the first `uv` whose SHA-256 is `uv_sha256` is the one run.
    pub uv_folders: Vec<PathBuf>,
    /// Lowercase hex. Empty when this build target has no pin, which refuses every uv.
    pub uv_sha256: String,
    pub check_timeout: Duration,
}

/// `python/envs/environments.json` as the node reads it (contracts 15.8). Keys it doesn't need are ignored: the file
/// ships with the node.
#[derive(Debug, Clone, Deserialize)]
struct EnvironmentCatalog {
    environments: BTreeMap<String, CatalogEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct CatalogEntry {
    lock: Option<String>,
    #[serde(default)]
    supported_amd_gfx_targets: Vec<String>,
    expected_download_gib: Option<f64>,
}

/// `deps/engines/uv.json` (contracts 15.8).
#[derive(Debug, Deserialize)]
struct UvPins {
    targets: BTreeMap<String, UvTarget>,
}

#[derive(Debug, Deserialize)]
struct UvTarget {
    binary_sha256: String,
}

/// `.rastai-ready` (contracts 15.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadyMarker {
    format_version: u32,
    lock_hash: String,
    python_version: String,
    torch_version: String,
    backend: String,
}

/// The sync record (contracts 8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncRecord {
    format_version: u32,
    pid: u32,
    process_group_id: u32,
    start_ticks: u64,
    boot_id: String,
}

/// A successful check line (contracts 15.2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckLine {
    pub format_version: u32,
    pub python_version: String,
    pub torch_version: String,
    pub backend: String,
    pub backend_version: String,
    pub visible_devices: Vec<String>,
}

/// A failed check's line (contracts 15.2).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckFailureLine {
    format_version: u32,
    error: String,
}

/// What an ensure works on once the request is checked.
#[derive(Debug, Clone)]
struct EnvironmentPlan {
    environment_id: String,
    lock_hash: String,
    project_folder: PathBuf,
    folder: PathBuf,
    sync_record: PathBuf,
    expected_download_bytes: u64,
}

/// One lock per environment folder, so two ensures never run two syncs into one folder (platform flow 1.3).
#[derive(Debug, Default)]
pub struct EnvironmentLocks {
    locks: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
}

/// A running uv or check: its process group is killed if the ensure is dropped before the process ends, and the sync
/// record, if any, goes with it. Once the process has ended, `identity` is None and dropping only removes the record.
/// `identity` is None from the start where `/proc` can't be read (macOS, Windows): there only the process itself is
/// killed on drop (`kill_on_drop`), not its children, and no sync record is written.
struct RunningProcess {
    identity: Option<ProcessIdentity>,
    record_path: Option<PathBuf>,
}

impl Drop for RunningProcess {
    fn drop(&mut self) {
        if let Some(identity) = self.identity.take() {
            kill_group_now(&identity);
        }
        if let Some(record_path) = &self.record_path {
            let _ = std::fs::remove_file(record_path);
        }
    }
}

// ---- Options ----

/// The product's options: the bundle beside the executable, uv there or on `PATH`, the pinned hash.
pub fn production_environment_options() -> EnvironmentOptions {
    let bundle_folder = executable_folder();
    let mut uv_folders = vec![bundle_folder.clone()];
    if let Some(path_value) = std::env::var_os(PATH_VARIABLE) {
        uv_folders.extend(std::env::split_paths(&path_value));
    }
    EnvironmentOptions {
        projects_folder: bundle_folder.join(BUNDLE_ENVIRONMENTS_FOLDER),
        uv_folders,
        uv_sha256: pinned_uv_sha256(build_target()),
        check_timeout: Duration::from_secs(CHECK_TIMEOUT_SECONDS),
    }
}

/// The folder of the running executable; the current folder when it can't be found, which holds no bundle.
fn executable_folder() -> PathBuf {
    let executable = std::env::current_exe().unwrap_or_default();
    executable.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The Rust target triple `uv.json` names this build by; empty for a target the release doesn't ship.
pub fn build_target() -> &'static str {
    match (std::env::consts::ARCH, std::env::consts::OS) {
        ("x86_64", "linux") => "x86_64-unknown-linux-gnu",
        ("aarch64", "linux") => "aarch64-unknown-linux-gnu",
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        ("x86_64", "windows") => "x86_64-pc-windows-msvc",
        _ => "",
    }
}

/// The SHA-256 `uv.json` pins for `target`; empty when it pins none (or can't be read), which refuses every uv.
pub fn pinned_uv_sha256(target: &str) -> String {
    let Ok(pins) = serde_json::from_str::<UvPins>(UV_PINS) else {
        return String::new();
    };
    match pins.targets.get(target) {
        Some(pin) => pin.binary_sha256.to_ascii_lowercase(),
        None => String::new(),
    }
}

// ---- Which environment ----

/// The environment this hardware selects (layout 7.6's table). `supported_amd_targets` is the rocm entry's list in
/// `environments.json`. NVIDIA wins over AMD (platform flow 1.2).
pub fn pick_environment_id(hardware: &HardwareProfile, supported_amd_targets: &[String]) -> EnvironmentChoice {
    let nvidia: Vec<&GpuInfo> = gpus_of(hardware, NVIDIA_VENDOR);
    let amd: Vec<&GpuInfo> = gpus_of(hardware, AMD_VENDOR);
    if let Some(mut choice) = nvidia_choice(hardware, &nvidia) {
        let unused_amd = unused_gpus(&amd, &choice.environment_id);
        add_unsupported(&mut choice, unused_amd);
        return choice;
    }
    let mut unsupported = unused_gpus(&nvidia, CUDA13_ENVIRONMENT);
    let (rocm_gpus, other_amd): (Vec<&GpuInfo>, Vec<&GpuInfo>) = amd
        .iter()
        .copied()
        .partition(|gpu| supported_amd_targets.contains(&gpu.architecture));
    unsupported.extend(unused_gpus(&other_amd, ROCM_ENVIRONMENT));
    if !rocm_gpus.is_empty() {
        let mut picked = choice(ROCM_ENVIRONMENT, Vec::new());
        add_unsupported(&mut picked, unsupported);
        return picked;
    }
    let mut picked = choice(CPU_ENVIRONMENT, Vec::new());
    if unsupported.is_empty() {
        picked.reasons.push(diagnostic(CODE_NO_USABLE_GPU, &[]));
    }
    add_unsupported(&mut picked, unsupported);
    picked
}

/// Notes the GPUs the environment can't use, as reasons and as their own list.
fn add_unsupported(choice: &mut EnvironmentChoice, unsupported: Vec<UnsupportedGpu>) {
    choice.reasons.extend(unsupported.iter().map(|gpu| gpu.reason.clone()));
    choice.unsupported_gpus.extend(unsupported);
}

/// The NVIDIA environment, or None when no NVIDIA GPU has a compute capability detection could read.
fn nvidia_choice(hardware: &HardwareProfile, nvidia: &[&GpuInfo]) -> Option<EnvironmentChoice> {
    let readable: Vec<&GpuInfo> = nvidia
        .iter()
        .copied()
        .filter(|gpu| compute_capability(&gpu.architecture).is_some())
        .collect();
    let first = readable.first()?;
    let driver_text = if first.driver_version.is_empty() {
        hardware.driver_version.clone()
    } else {
        first.driver_version.clone()
    };
    let driver_is_new = driver_major(&driver_text).is_some_and(|major| major >= CUDA13_MIN_DRIVER_MAJOR);
    if !driver_is_new {
        let shown_driver = if driver_text.trim().is_empty() {
            UNKNOWN_DRIVER
        } else {
            driver_text.as_str()
        };
        let reason = diagnostic(CODE_DRIVER_TOO_OLD, &[("driver_version", shown_driver)]);
        return Some(choice(CUDA126_ENVIRONMENT, vec![reason]));
    }
    let (new_gpus, old_gpus): (Vec<&GpuInfo>, Vec<&GpuInfo>) =
        readable.iter().copied().partition(|gpu| is_cuda13_gpu(gpu));
    if new_gpus.is_empty() {
        return Some(choice(CUDA126_ENVIRONMENT, Vec::new()));
    }
    // A box with both generations runs cuda13 on the newer GPUs; cuda13 has no kernels for the older ones.
    let mut picked = choice(CUDA13_ENVIRONMENT, Vec::new());
    add_unsupported(&mut picked, unused_gpus(&old_gpus, CUDA13_ENVIRONMENT));
    Some(picked)
}

fn is_cuda13_gpu(gpu: &GpuInfo) -> bool {
    compute_capability(&gpu.architecture).is_some_and(|capability| capability >= CUDA13_MIN_COMPUTE_CAPABILITY)
}

/// `sm_120` → (12, 0), `sm_75` → (7, 5), `sm_61` → (6, 1): the last digit is the minor version.
fn compute_capability(architecture: &str) -> Option<(u32, u32)> {
    let digits = architecture.strip_prefix(NVIDIA_ARCHITECTURE_PREFIX)?;
    if digits.len() < 2 || !digits.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    let (major, minor) = digits.split_at(digits.len() - 1);
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// `595.91.07` → 595.
fn driver_major(driver_version: &str) -> Option<u32> {
    driver_version.trim().split('.').next()?.parse().ok()
}

fn gpus_of<'a>(hardware: &'a HardwareProfile, vendor: &str) -> Vec<&'a GpuInfo> {
    hardware.gpus.iter().filter(|gpu| gpu.vendor == vendor).collect()
}

/// RRS-H4004 for each GPU the environment can't use, with the GPU's index.
fn unused_gpus(gpus: &[&GpuInfo], environment_id: &str) -> Vec<UnsupportedGpu> {
    let mut reasons = Vec::new();
    for gpu in gpus {
        let architecture = if gpu.architecture.is_empty() {
            UNKNOWN_ARCHITECTURE
        } else {
            gpu.architecture.as_str()
        };
        let index = gpu.index.to_string();
        let values = [
            ("gpu_index", index.as_str()),
            ("architecture", architecture),
            ("backend", environment_id),
        ];
        reasons.push(UnsupportedGpu {
            gpu_index: gpu.index,
            vendor: gpu.vendor.clone(),
            reason: diagnostic(CODE_ARCHITECTURE_UNSUPPORTED, &values),
        });
    }
    reasons
}

fn choice(environment_id: &str, reasons: Vec<Diagnostic>) -> EnvironmentChoice {
    EnvironmentChoice {
        environment_id: environment_id.to_string(),
        reasons,
        unsupported_gpus: Vec::new(),
    }
}

/// The vendor whose GPUs an environment computes on; None for `cpu`.
pub fn environment_vendor(environment_id: &str) -> Option<&'static str> {
    match environment_id {
        CUDA13_ENVIRONMENT | CUDA126_ENVIRONMENT => Some(NVIDIA_VENDOR),
        ROCM_ENVIRONMENT => Some(AMD_VENDOR),
        _ => None,
    }
}

/// The environments this hardware may use: `cpu` always, the picked one, and `cuda126` where `cuda13` is picked.
/// `rocm` only ever when the pick is `rocm`, so it is never forced onto a chip `environments.json` doesn't list.
pub fn usable_environment_ids(choice: &EnvironmentChoice) -> Vec<String> {
    let mut usable = vec![CPU_ENVIRONMENT.to_string()];
    if choice.environment_id != CPU_ENVIRONMENT {
        usable.push(choice.environment_id.clone());
    }
    if choice.environment_id == CUDA13_ENVIRONMENT {
        usable.push(CUDA126_ENVIRONMENT.to_string());
    }
    usable
}

/// The node's pick from its own hardware and its bundle's list of AMD targets.
pub fn node_environment_choice(state: &NodeState) -> EnvironmentChoice {
    let supported = match read_catalog(&state.job_options.uv_environments.projects_folder) {
        Ok(catalog) => supported_amd_targets(&catalog),
        Err(_) => Vec::new(),
    };
    pick_environment_id(&current_hardware(state), &supported)
}

/// The rocm entry's supported gfx targets.
fn supported_amd_targets(catalog: &EnvironmentCatalog) -> Vec<String> {
    match catalog.environments.get(ROCM_ENVIRONMENT) {
        Some(entry) => entry.supported_amd_gfx_targets.clone(),
        None => Vec::new(),
    }
}

/// The pick for a hardware profile, reading the AMD targets from `projects_folder`; for `run_node`, before the node
/// state exists.
pub fn pick_for_bundle(hardware: &HardwareProfile, projects_folder: &Path) -> EnvironmentChoice {
    let supported = match read_catalog(projects_folder) {
        Ok(catalog) => supported_amd_targets(&catalog),
        Err(_) => Vec::new(),
    };
    pick_environment_id(hardware, &supported)
}

// ---- Ensure ----

/// Makes the environment ready, streaming progress on `progress`, and returns its info (contracts 4.4). Dropping the
/// returned future stops a running uv: its process group is killed and no marker is written.
pub async fn ensure_environment(
    state: &NodeState,
    request: EnsureEnvironmentRequest,
    progress: mpsc::Sender<EnvironmentProgress>,
) -> Result<EnvironmentInfo, NodeError> {
    let plan = plan_environment(state, &request)?;
    let _held = hold_environment_lock(state, &plan, &progress).await?;
    if let Some(marker) = read_ready_marker(&plan.folder, &plan.lock_hash) {
        send_progress(&progress, &plan, STATE_READY, 1.0, "already ready").await?;
        return Ok(environment_info(&plan, &marker).await);
    }
    prepare_fresh_folder(state, &plan).await?;
    let uv_path = find_pinned_uv(&state.job_options.uv_environments).await?;
    let expected = format!("expected download {}", gib_text(plan.expected_download_bytes));
    send_progress(&progress, &plan, STATE_RESOLVING, 0.0, &expected).await?;
    run_uv_sync(state, &plan, &uv_path, &progress).await?;
    send_progress(
        &progress,
        &plan,
        STATE_VERIFYING,
        0.0,
        "python -I -m rastai_worker check",
    )
    .await?;
    let check = run_environment_check(state, &plan).await?;
    let marker = ready_marker_of(&plan, &check);
    if let Err(reason) = write_ready_marker(&plan.folder, &marker) {
        // RRS-H2004 deletes the folder (contracts 4.4), as every failed sync does.
        let _ = remove_folder(&plan.folder).await;
        return Err(sync_failed(&plan, &reason));
    }
    send_progress(&progress, &plan, STATE_READY, 1.0, "ready").await?;
    Ok(environment_info(&plan, &marker).await)
}

/// `GetHardwareResponse.environments` (contracts 4.4, "`EnsureEnvironment` from the daemon"): one entry per id, the
/// folder `environment_folder` would run its jobs in. First each environment the bundle ships with a lock for a
/// backend this hardware can use, by id: its ready uv folder, else its developer-named folder (`ready`, no lock
/// hash), else `ready` false with its lock hash and expected download. Then, by id, each developer-named folder of an
/// id not listed yet, `ready` true.
pub async fn list_environments(state: &NodeState) -> Vec<EnvironmentInfo> {
    let mut listed = bundle_environments(state).await;
    let mut named_ids: Vec<&String> = state
        .job_options
        .environments
        .iter()
        .map(|environment| &environment.environment_id)
        .collect();
    named_ids.sort();
    named_ids.dedup();
    for environment_id in named_ids {
        if listed.iter().any(|info| &info.environment_id == environment_id) {
            continue;
        }
        if let Some(folder) = developer_folder(&state.job_options.environments, environment_id) {
            listed.push(named_environment_info(environment_id, &folder, 0));
        }
    }
    listed
}

/// The entries of the bundle's environments this hardware can use, by id (see `list_environments`).
async fn bundle_environments(state: &NodeState) -> Vec<EnvironmentInfo> {
    let Ok(catalog) = read_catalog(&state.job_options.uv_environments.projects_folder) else {
        return Vec::new();
    };
    let usable = usable_environment_ids(&node_environment_choice(state));
    let mut listed = Vec::new();
    for environment_id in catalog.environments.keys().filter(|id| usable.contains(*id)) {
        let Ok(plan) = plan_for(state, &catalog, environment_id) else {
            continue;
        };
        if let Some(marker) = read_ready_marker(&plan.folder, &plan.lock_hash) {
            listed.push(environment_info(&plan, &marker).await);
        } else if let Some(folder) = developer_folder(&state.job_options.environments, environment_id) {
            listed.push(named_environment_info(
                environment_id,
                &folder,
                plan.expected_download_bytes,
            ));
        } else {
            listed.push(missing_environment_info(&plan));
        }
    }
    listed
}

/// A developer-named folder: ready as it is, with no lock of the bundle's.
fn named_environment_info(environment_id: &str, folder: &Path, expected_download_bytes: u64) -> EnvironmentInfo {
    EnvironmentInfo {
        environment_id: environment_id.to_string(),
        path: path_text(folder),
        ready: true,
        expected_download_bytes,
        ..EnvironmentInfo::default()
    }
}

/// An environment the bundle ships that no folder serves yet: what `system.env.install` would sync.
fn missing_environment_info(plan: &EnvironmentPlan) -> EnvironmentInfo {
    EnvironmentInfo {
        environment_id: plan.environment_id.clone(),
        lock_hash: plan.lock_hash.clone(),
        ready: false,
        expected_download_bytes: plan.expected_download_bytes,
        ..EnvironmentInfo::default()
    }
}

/// The folder of a ready environment with this id and the bundle's lock; None when there is none. The job supervisor
/// runs jobs there.
pub fn ready_environment_folder(state: &NodeState, environment_id: &str) -> Option<PathBuf> {
    ready_environment(state, environment_id).map(|(folder, _)| folder)
}

/// The folder of a ready environment with this id and the bundle's lock, and that lock's hash; None when there is
/// none. A `doctor_selftest` job records the hash its verdicts were made under (contracts 4.4).
pub fn ready_environment(state: &NodeState, environment_id: &str) -> Option<(PathBuf, String)> {
    let plan = uv_environment_plan(state, environment_id)?;
    read_ready_marker(&plan.folder, &plan.lock_hash)?;
    Some((plan.folder, plan.lock_hash))
}

/// Whether a named environment folder (the daemon's list of `<data>/envs/`, the tests' folders) may run jobs: the one
/// rule for both the node and the daemon (contracts 4.4, "Which folder runs an id's jobs", M2-19). Only a developer's
/// folder is: one whose name isn't uv-shaped (`cpu-dev`, linked to `.dev/envs/cpu`), taken as it is. A folder named
/// like a uv folder, `<environment id>-<12 hex>`, never is, even with its own complete marker: the node's own uv
/// folder of the bundle's current lock is found by `ready_environment_folder`, and any other is a folder a killed or
/// failed sync left or one of an older bundle's lock, whose packages a job must not run on.
pub fn is_usable_named_environment(folder: &Path) -> bool {
    uv_folder_hash12(folder).is_none()
}

/// The folder a job of this id runs in (contracts 4.4, "Which folder runs an id's jobs"): the node's uv folder of the
/// bundle's current lock when its marker holds that lock; else a developer-named folder of the id, the first in byte
/// order of the names when the starter named several; else None. `GetHardware` lists the same folder per id.
pub fn environment_folder(state: &NodeState, environment_id: &str) -> Option<PathBuf> {
    if let Some(folder) = ready_environment_folder(state, environment_id) {
        return Some(folder);
    }
    developer_folder(&state.job_options.environments, environment_id)
}

/// The developer-named folder of an id that runs its jobs: the first by name, as bytes, among the usable ones.
fn developer_folder(environments: &[JobEnvironment], environment_id: &str) -> Option<PathBuf> {
    let mut folders: Vec<&PathBuf> = environments
        .iter()
        .filter(|environment| environment.environment_id == environment_id)
        .map(|environment| &environment.folder)
        .filter(|folder| is_usable_named_environment(folder))
        .collect();
    folders.sort_by(|left, right| folder_name_bytes(left).cmp(folder_name_bytes(right)));
    folders.first().map(|folder| (*folder).clone())
}

fn folder_name_bytes(folder: &Path) -> &[u8] {
    folder
        .file_name()
        .map(|name| name.as_encoded_bytes())
        .unwrap_or_default()
}

/// The 12 hex digits of a folder named `<environment id>-<12 lowercase hex>`; None for any other name.
fn uv_folder_hash12(folder: &Path) -> Option<String> {
    let name = folder.file_name()?.to_str()?;
    let (environment_id, suffix) = name.rsplit_once('-')?;
    let is_hex = suffix
        .chars()
        .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character));
    let is_uv_name = is_valid_environment_id(environment_id) && suffix.len() == LOCK_HASH12_LENGTH && is_hex;
    is_uv_name.then(|| suffix.to_string())
}

fn uv_environment_plan(state: &NodeState, environment_id: &str) -> Option<EnvironmentPlan> {
    if !is_valid_environment_id(environment_id) {
        return None;
    }
    let catalog = read_catalog(&state.job_options.uv_environments.projects_folder).ok()?;
    plan_for(state, &catalog, environment_id).ok()
}

/// The request checked against the bundle and the hardware, before anything is written (contracts 4.4).
fn plan_environment(state: &NodeState, request: &EnsureEnvironmentRequest) -> Result<EnvironmentPlan, NodeError> {
    if !request.plugin_id.is_empty() || !request.plugin_version.is_empty() {
        return Err(NodeError::FeatureNotAvailable {
            command_id: ENSURE_ENVIRONMENT_COMMAND.to_string(),
        });
    }
    let choice = node_environment_choice(state);
    let environment_id = if request.environment_id.is_empty() {
        choice.environment_id.clone()
    } else {
        request.environment_id.clone()
    };
    if !is_valid_environment_id(&environment_id) {
        return Err(not_provided(state, &format!("environment {environment_id:?}")));
    }
    if !usable_environment_ids(&choice).contains(&environment_id) {
        return Err(not_provided(
            state,
            &format!("environment {environment_id} on this hardware"),
        ));
    }
    let catalog = read_catalog(&state.job_options.uv_environments.projects_folder)
        .map_err(|_| not_provided(state, &format!("environment {environment_id}")))?;
    let plan = plan_for(state, &catalog, &environment_id)?;
    if !request.lock_hash.is_empty() && request.lock_hash != plan.lock_hash {
        let capability = format!("environment {environment_id} with lock {}", request.lock_hash);
        return Err(not_provided(state, &bounded_text(&capability)));
    }
    Ok(plan)
}

/// The plan for one environment of the catalog: its project, its lock's hash and its folders.
fn plan_for(
    state: &NodeState,
    catalog: &EnvironmentCatalog,
    environment_id: &str,
) -> Result<EnvironmentPlan, NodeError> {
    let lacks = || not_provided(state, &format!("environment {environment_id}"));
    let entry = catalog.environments.get(environment_id).ok_or_else(lacks)?;
    if entry.lock.is_none() || !is_valid_environment_id(environment_id) {
        return Err(lacks());
    }
    let project_folder = state.job_options.uv_environments.projects_folder.join(environment_id);
    if !project_folder.join(PROJECT_FILE).is_file() {
        return Err(lacks());
    }
    let lock_bytes = std::fs::read(project_folder.join(LOCK_FILE)).map_err(|_| lacks())?;
    let lock_hash = hash_bytes(&lock_bytes);
    let lock_hash12 = lock_hash12(&lock_hash).ok_or_else(lacks)?;
    Ok(EnvironmentPlan {
        environment_id: environment_id.to_string(),
        folder: environment_dir(&state.paths, environment_id, &lock_hash12),
        sync_record: environment_sync_record_path(&state.paths, environment_id, &lock_hash12),
        lock_hash,
        project_folder,
        expected_download_bytes: expected_download_bytes(catalog, environment_id),
    })
}

/// Lowercase letters, digits, `_` and `-`, starting with a letter or digit: never `..`, a separator or a drive.
pub fn is_valid_environment_id(environment_id: &str) -> bool {
    let mut characters = environment_id.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    let allowed = |character: char| character.is_ascii_lowercase() || character.is_ascii_digit();
    environment_id.len() <= ENVIRONMENT_ID_MAX_LENGTH
        && allowed(first)
        && characters.all(|character| allowed(character) || character == '_' || character == '-')
}

/// The first 12 hex digits of a `blake3:<64 hex>` hash; None for anything else, so nothing else reaches a path.
pub fn lock_hash12(lock_hash: &str) -> Option<String> {
    let hex = lock_hash.strip_prefix(LOCK_HASH_PREFIX)?;
    let is_hex = hex
        .chars()
        .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character));
    if hex.len() != LOCK_HASH_HEX_LENGTH || !is_hex {
        return None;
    }
    Some(hex[..LOCK_HASH12_LENGTH].to_string())
}

/// The bytes the disk check asks for: the measured cold download, or for an environment not measured yet the largest
/// measured one among the locked environments (an overestimate is a refusal the user can fix; an underestimate is a
/// full disk mid-sync).
fn expected_download_bytes(catalog: &EnvironmentCatalog, environment_id: &str) -> u64 {
    let measured = catalog
        .environments
        .get(environment_id)
        .and_then(|entry| entry.expected_download_gib);
    let largest_locked = catalog
        .environments
        .values()
        .filter(|entry| entry.lock.is_some())
        .filter_map(|entry| entry.expected_download_gib)
        .fold(0.0_f64, f64::max);
    gib_to_bytes(measured.unwrap_or(largest_locked))
}

fn gib_to_bytes(gib: f64) -> u64 {
    if !gib.is_finite() || gib <= 0.0 {
        return 0;
    }
    // The cast saturates at u64::MAX, which only makes the check stricter.
    (gib * BYTES_PER_GIB).ceil() as u64
}

fn gib_text(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / BYTES_PER_GIB)
}

fn read_catalog(projects_folder: &Path) -> Result<EnvironmentCatalog, String> {
    let path = projects_folder.join(ENVIRONMENTS_CATALOG_FILE);
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{} can't be read: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{} isn't an environments list: {error}", path.display()))
}

/// Takes the folder's lock. A caller that has to wait is told so first, so it isn't left without an item while
/// another ensure syncs for minutes (contracts 4.4).
async fn hold_environment_lock(
    state: &NodeState,
    plan: &EnvironmentPlan,
    progress: &mpsc::Sender<EnvironmentProgress>,
) -> Result<tokio::sync::OwnedMutexGuard<()>, NodeError> {
    let lock = environment_lock(&state.environment_locks, &plan.folder);
    if let Ok(held) = Arc::clone(&lock).try_lock_owned() {
        return Ok(held);
    }
    send_progress(progress, plan, STATE_RESOLVING, 0.0, WAITING_MESSAGE).await?;
    Ok(lock.lock_owned().await)
}

fn environment_lock(locks: &EnvironmentLocks, folder: &Path) -> Arc<tokio::sync::Mutex<()>> {
    let mut table = locks.locks.lock().unwrap_or_else(PoisonError::into_inner);
    let lock = table.entry(folder.to_path_buf()).or_default();
    Arc::clone(lock)
}

// ---- Before uv: a leftover uv, the old folder, the disk ----

/// Stops a uv a killed node left running, deletes the folder without a marker, then checks the disk. Nothing is
/// downloaded before the disk check passes.
async fn prepare_fresh_folder(state: &NodeState, plan: &EnvironmentPlan) -> Result<(), NodeError> {
    stop_leftover_sync(&plan.sync_record).await;
    remove_folder(&plan.folder)
        .await
        .map_err(|reason| sync_failed(plan, &reason))?;
    let envs = environments_dir(&state.paths);
    std::fs::create_dir_all(&envs).map_err(|error| sync_failed(plan, &format!("{}: {error}", envs.display())))?;
    let margin = state
        .settings
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .free_space_margin_bytes;
    check_free_space(&envs, plan.expected_download_bytes, margin)?;
    Ok(())
}

/// Kills the process group a sync record names, if its leader is still the recorded process, and waits until it is
/// gone. The record is removed either way.
async fn stop_leftover_sync(record_path: &Path) {
    let target = read_sync_record(record_path).and_then(|record| sync_record_target(&record, own_process_group()));
    if let Some(identity) = target
        && is_running_process(&identity)
    {
        let _ = signal_process_group(&identity, GroupSignal::Kill).await;
        wait_until_gone(&identity).await;
    }
    let _ = std::fs::remove_file(record_path);
}

/// The process group a sync record may make the node kill: a pid above 1 that leads its own group, never the node's
/// own group, and only when the node knows its own group. A damaged or stale record naming pid 1 would otherwise be
/// `kill -- -1` (every process the user may signal), and one naming the node's group would kill the node (and, when it
/// is embedded, the daemon).
fn sync_record_target(record: &SyncRecord, node_group: Option<u32>) -> Option<ProcessIdentity> {
    let identity = ProcessIdentity {
        pid: record.pid,
        process_group_id: record.process_group_id,
        start_ticks: record.start_ticks,
        boot_id: record.boot_id.clone(),
    };
    is_killable_group(&identity, node_group).then_some(identity)
}

/// The rule every group kill of this file passes first (`leads_own_group`, as `job.json`'s `recorded_process`), plus:
/// not the node's own group.
fn is_killable_group(identity: &ProcessIdentity, node_group: Option<u32>) -> bool {
    let Some(node_group) = node_group else {
        return false;
    };
    leads_own_group(identity.pid, identity.process_group_id) && identity.process_group_id != node_group
}

async fn wait_until_gone(identity: &ProcessIdentity) {
    let started = Instant::now();
    while is_running_process(identity) && started.elapsed() < LEFTOVER_SYNC_WAIT {
        tokio::time::sleep(LEFTOVER_SYNC_POLL).await;
    }
}

/// Deletes a folder and everything in it, on a blocking thread: an environment holds tens of thousands of files.
async fn remove_folder(folder: &Path) -> Result<(), String> {
    if !folder.exists() {
        return Ok(());
    }
    let owned = folder.to_path_buf();
    let removed = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&owned)).await;
    match removed {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(format!("{} can't be removed: {error}", folder.display())),
        Err(error) => Err(format!("{} can't be removed: {error}", folder.display())),
    }
}

/// The first uv in the options' folders whose SHA-256 is the pinned one; RRS-H2001 naming the first uv found (or
/// where it should be) when none is.
async fn find_pinned_uv(options: &EnvironmentOptions) -> Result<PathBuf, NodeError> {
    let mut first_found = None;
    for folder in &options.uv_folders {
        let candidate = folder.join(UV_PROGRAM);
        if !candidate.is_file() {
            continue;
        }
        if first_found.is_none() {
            first_found = Some(candidate.clone());
        }
        let hash = file_sha256(&candidate).await;
        if !options.uv_sha256.is_empty() && hash.as_deref() == Some(options.uv_sha256.as_str()) {
            return Ok(candidate);
        }
    }
    let expected_place = options.uv_folders.first().map(|folder| folder.join(UV_PROGRAM));
    let path = first_found
        .or(expected_place)
        .unwrap_or_else(|| PathBuf::from(UV_PROGRAM));
    Err(NodeError::UvUnusable { path })
}

/// The file's SHA-256 in lowercase hex, read in pieces on a blocking thread.
async fn file_sha256(path: &Path) -> Option<String> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || file_sha256_now(&owned))
        .await
        .ok()?
}

fn file_sha256_now(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; HASH_READ_BYTES];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer).ok()?;
        if read == 0 {
            return Some(hasher.finish_hex());
        }
        hasher.update(&buffer[..read]);
    }
}

// ---- uv ----

/// Runs uv and streams its lines as progress. Every failure deletes the folder (contracts 4.4) and says why with its
/// code.
async fn run_uv_sync(
    state: &NodeState,
    plan: &EnvironmentPlan,
    uv_path: &Path,
    progress: &mpsc::Sender<EnvironmentProgress>,
) -> Result<(), NodeError> {
    let synced = sync_with_uv(state, plan, uv_path, progress).await;
    if synced.is_err() {
        let _ = remove_folder(&plan.folder).await;
    }
    synced
}

async fn sync_with_uv(
    state: &NodeState,
    plan: &EnvironmentPlan,
    uv_path: &Path,
    progress: &mpsc::Sender<EnvironmentProgress>,
) -> Result<(), NodeError> {
    let mut child = spawn_uv(state, plan, uv_path).map_err(|reason| sync_failed(plan, &reason))?;
    // The record can only follow the spawn: uv's pid doesn't exist before it. It is written before anything else, so a
    // node killed in the few microseconds between leaves a uv nothing records; the next ensure deletes the folder and
    // starts its own uv beside it (a known limit, contracts-changes M2-16). Where `/proc` can't be read (macOS,
    // Windows) there is no identity, so no record is written and the kill -9 recovery doesn't exist there.
    let mut running = RunningProcess {
        identity: child.id().and_then(read_process_identity),
        record_path: Some(plan.sync_record.clone()),
    };
    if let Some(identity) = &running.identity {
        write_sync_record(&plan.sync_record, identity).map_err(|reason| sync_failed(plan, &reason))?;
    }
    let tail = follow_uv_output(&mut child, plan, progress).await?;
    let status = child
        .wait()
        .await
        .map_err(|error| sync_failed(plan, &error.to_string()))?;
    running.identity = None;
    drop(running);
    if status.success() {
        return Ok(());
    }
    Err(uv_failure(plan, &tail, &status.to_string()))
}

/// `uv sync --frozen --no-dev --project <project>`: a fixed argument list, no shell, the allowlisted environment, its
/// own process group, and killed if its handle is dropped. It runs in the project folder: the bundle's own, so the
/// folder the node happened to start in (a user's folder) never shapes what uv reads.
fn spawn_uv(state: &NodeState, plan: &EnvironmentPlan, uv_path: &Path) -> Result<Child, String> {
    let variables = uv_variables(&node_variables(), &state.paths, &plan.folder);
    let mut command = Command::new(uv_path);
    command
        .args(UV_ARGUMENTS)
        .arg(&plan.project_folder)
        .current_dir(&plan.project_folder)
        .env_clear()
        .envs(variables)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    in_new_process_group(&mut command);
    command
        .spawn()
        .map_err(|error| format!("{} can't be started: {error}", uv_path.display()))
}

#[cfg(unix)]
fn in_new_process_group(command: &mut Command) {
    command.process_group(0);
}

/// Process groups are Unix; on Windows a dropped call still kills uv itself (`kill_on_drop`).
#[cfg(not(unix))]
fn in_new_process_group(_command: &mut Command) {}

/// The node's own environment variables. One that isn't UTF-8 can't be one uv is given, so it is skipped.
fn node_variables() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

/// uv's environment: the allowlisted variables of the node's own, then layout 7.6's. Nothing else, so neither a
/// user's `UV_*` nor `HSA_OVERRIDE_GFX_VERSION` ever reaches uv.
pub fn uv_variables(node_variables: &[(String, String)], paths: &DataPaths, folder: &Path) -> Vec<(String, String)> {
    let mut variables = copied_variables(node_variables);
    variables.push(("UV_PROJECT_ENVIRONMENT".to_string(), path_text(folder)));
    variables.push(("UV_CACHE_DIR".to_string(), path_text(&uv_cache_dir(paths))));
    variables.push(("UV_PYTHON".to_string(), PYTHON_VERSION.to_string()));
    variables.push(("UV_PYTHON_PREFERENCE".to_string(), PYTHON_PREFERENCE.to_string()));
    variables.push(("UV_PYTHON_INSTALL_DIR".to_string(), path_text(&python_dir(paths))));
    variables.push(("UV_NO_CONFIG".to_string(), ON.to_string()));
    // Plain lines for the progress reader: no progress bars, no colour codes.
    variables.push(("UV_NO_PROGRESS".to_string(), ON.to_string()));
    variables.push(("NO_COLOR".to_string(), ON.to_string()));
    variables
}

fn copied_variables(node_variables: &[(String, String)]) -> Vec<(String, String)> {
    node_variables
        .iter()
        .filter(|(name, _)| COPIED_VARIABLES.contains(&name.as_str()) || name.starts_with(COPIED_VARIABLE_PREFIX))
        .cloned()
        .collect()
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Reads uv's stderr to its end, offering a progress for each line, and returns the last lines for the failure
/// reason. A line is offered without waiting: when the caller reads slowly and the channel is full the line is
/// dropped (it is still in the tail), so uv's pipe keeps draining and uv never blocks on it. A caller that stopped
/// listening ends the sync.
async fn follow_uv_output(
    child: &mut Child,
    plan: &EnvironmentPlan,
    progress: &mpsc::Sender<EnvironmentProgress>,
) -> Result<Vec<String>, NodeError> {
    let mut tail: Vec<String> = Vec::new();
    let Some(stderr) = child.stderr.take() else {
        return Ok(tail);
    };
    let mut reader = BufReader::new(stderr);
    let mut step = STATE_RESOLVING;
    let mut last_line_dropped = false;
    while let Some(bytes) = read_bounded_line(&mut reader, UV_LINE_MAX_BYTES)
        .await
        .map_err(|error| sync_failed(plan, &error.to_string()))?
    {
        let line = printable_line(&bytes);
        if line.is_empty() {
            continue;
        }
        step = uv_line_step(&line).unwrap_or(step);
        last_line_dropped = !offer_progress(progress, plan, step, &line)?;
        tail.push(line);
        if tail.len() > UV_TAIL_LINES {
            tail.remove(0);
        }
    }
    // uv has closed its output, so waiting can't block it now: the caller gets the step uv ended in even when the
    // line that said so was dropped, and a failure after it names that step (contracts 4.4).
    if let (true, Some(line)) = (last_line_dropped, tail.last()) {
        send_progress(progress, plan, step, 0.0, line).await?;
    }
    Ok(tail)
}

/// One line of at most `max_bytes` bytes, without its newline; the rest of a longer line is read and dropped, so a
/// line without an end can't fill memory. None at the end of the stream.
pub async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let mut read_any = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(read_any.then_some(line));
        }
        read_any = true;
        let newline = available.iter().position(|byte| *byte == b'\n');
        let take = newline.unwrap_or(available.len());
        let room = max_bytes.saturating_sub(line.len());
        line.extend_from_slice(&available[..take.min(room)]);
        let consumed = newline.map_or(take, |position| position + 1);
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(Some(line));
        }
    }
}

/// The step a uv line belongs to, from its first word; None for a line that names none.
pub fn uv_line_step(line: &str) -> Option<&'static str> {
    let first_word = line.split_whitespace().next()?;
    UV_LINE_STEPS
        .iter()
        .find(|(word, _)| *word == first_word)
        .map(|(_, step)| *step)
}

/// Untrusted bytes as one line of printable text: invalid UTF-8 replaced, terminal escape sequences and hidden format
/// characters (bidi controls, zero-width characters) dropped, other control characters made spaces, runs of spaces
/// folded, cut to `MESSAGE_MAX_CHARACTERS`.
pub fn printable_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut cleaned = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == ESCAPE {
            skip_escape_sequence(&mut characters);
            continue;
        }
        if is_hidden_character(character) {
            continue;
        }
        let shown = if character.is_control() { ' ' } else { character };
        cleaned.push(shown);
    }
    bounded_text(&cleaned.split_whitespace().collect::<Vec<&str>>().join(" "))
}

/// Drops the rest of an ANSI escape: `ESC [` parameters and one final letter, or the one character after `ESC`.
fn skip_escape_sequence(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if characters.peek() != Some(&'[') {
        characters.next();
        return;
    }
    characters.next();
    for character in characters.by_ref() {
        if character.is_ascii_alphabetic() {
            return;
        }
    }
}

fn is_hidden_character(character: char) -> bool {
    HIDDEN_CHARACTER_RANGES
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&character))
}

fn bounded_text(text: &str) -> String {
    text.chars().take(MESSAGE_MAX_CHARACTERS).collect()
}

/// Why uv failed, as its code (platform flow 1.3): a hash mismatch, a full disk, a platform the lock can't install on,
/// or any other failure with uv's last line.
fn uv_failure(plan: &EnvironmentPlan, tail: &[String], exit_text: &str) -> NodeError {
    for line in tail.iter().rev() {
        let lowered = line.to_lowercase();
        if lowered.contains(HASH_MISMATCH_TEXT) {
            return NodeError::EnvironmentPackageHashMismatch {
                package: quoted_package(line),
            };
        }
        if lowered.contains(DISK_FULL_TEXT) {
            return NodeError::Store(StoreError::DiskFull { reason: line.clone() });
        }
        if PLATFORM_TEXTS.iter().any(|text| lowered.contains(text)) {
            return NodeError::EnvironmentPlatformUnsupported {
                environment_id: plan.environment_id.clone(),
            };
        }
    }
    let reason = match tail.last() {
        Some(line) => line.clone(),
        None => format!("uv exited with {exit_text}"),
    };
    sync_failed(plan, &reason)
}

/// The first backquoted name in a uv line (`torch==2.14.1`), or "unknown".
fn quoted_package(line: &str) -> String {
    let mut parts = line.split(BACKTICK);
    parts.next();
    match parts.next() {
        Some(name) if !name.is_empty() => bounded_text(name),
        _ => UNKNOWN_PACKAGE.to_string(),
    }
}

fn write_sync_record(record_path: &Path, identity: &ProcessIdentity) -> Result<(), String> {
    let record = SyncRecord {
        format_version: FILE_FORMAT_VERSION,
        pid: identity.pid,
        process_group_id: identity.process_group_id,
        start_ticks: identity.start_ticks,
        boot_id: identity.boot_id.clone(),
    };
    let text = serde_json::to_string(&record).map_err(|error| error.to_string())?;
    let temporary = record_path.with_extension(SYNC_RECORD_TEMPORARY_EXTENSION);
    write_file_atomically(record_path, &temporary, text.as_bytes())
}

fn read_sync_record(record_path: &Path) -> Option<SyncRecord> {
    let text = read_small_file(record_path)?;
    let record: SyncRecord = serde_json::from_str(&text).ok()?;
    (record.format_version == FILE_FORMAT_VERSION).then_some(record)
}

/// SIGKILL to a whole process group from a `Drop`, where nothing can wait: the `kill` tool, as every signal of this
/// crate is sent (jobs/signals.rs), after checking the leader is still the recorded process.
fn kill_group_now(identity: &ProcessIdentity) {
    if !is_killable_group(identity, own_process_group()) || !is_running_process(identity) {
        return;
    }
    let group_target = format!("-{}", identity.process_group_id);
    let _ = std::process::Command::new("kill")
        .args(["-s", signal_name(GroupSignal::Kill), "--", &group_target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

// ---- The check ----

/// Runs `<env>/bin/python -I -m rastai_worker check` and reads its line. A failure keeps the folder and writes no
/// marker (RRS-H2003).
async fn run_environment_check(state: &NodeState, plan: &EnvironmentPlan) -> Result<CheckLine, NodeError> {
    let check_failed = |reason: &str| NodeError::EnvironmentCheckFailed {
        environment_id: plan.environment_id.clone(),
        reason: bounded_text(reason),
    };
    let python = environment_python(&plan.folder);
    let mut command = Command::new(&python);
    // The bundle's project folder, as uv's: `-I` already keeps the working folder off `sys.path`, and this one holds
    // only the project's two files.
    command
        .args(CHECK_ARGUMENTS)
        .current_dir(&plan.project_folder)
        .env_clear()
        .envs(copied_variables(&node_variables()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    in_new_process_group(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| check_failed(&format!("{} can't be started: {error}", python.display())))?;
    let mut guard = RunningProcess {
        identity: child.id().and_then(read_process_identity),
        record_path: None,
    };
    let timeout = state.job_options.uv_environments.check_timeout;
    let finished = tokio::time::timeout(timeout, read_check_output(&mut child)).await;
    let Ok(Ok((stdout, success))) = finished else {
        return Err(check_failed(&format!(
            "it didn't finish within {} s",
            timeout.as_secs()
        )));
    };
    guard.identity = None;
    let line = read_check_result(&stdout, success).map_err(|reason| check_failed(&reason))?;
    check_backend(&plan.environment_id, &line).map_err(|reason| check_failed(&reason))?;
    Ok(line)
}

/// The check's stdout (at most `CHECK_OUTPUT_MAX_BYTES`; the rest is read and dropped) and whether it exited 0.
async fn read_check_output(child: &mut Child) -> std::io::Result<(Vec<u8>, bool)> {
    let mut kept = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let mut buffer = vec![0_u8; HASH_READ_BYTES.min(CHECK_OUTPUT_MAX_BYTES)];
        loop {
            let read = stdout.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            let room = CHECK_OUTPUT_MAX_BYTES.saturating_sub(kept.len());
            kept.extend_from_slice(&buffer[..read.min(room)]);
        }
    }
    let status = child.wait().await?;
    Ok((kept, status.success()))
}

/// The check line of an exit 0, or the reason of a failure: the failure line's `error`, or that the output wasn't one.
pub fn read_check_result(stdout: &[u8], exited_zero: bool) -> Result<CheckLine, String> {
    if exited_zero {
        return parse_check_line(stdout);
    }
    let text = single_line(stdout).map_err(|_| "it failed without a check line".to_string())?;
    match serde_json::from_str::<CheckFailureLine>(text) {
        Ok(failure) if failure.format_version == FILE_FORMAT_VERSION => Err(printable_line(failure.error.as_bytes())),
        _ => Err("it failed without a check line".to_string()),
    }
}

/// A success line read strictly (contracts 15.2): one line, exactly its keys, bounded values.
pub fn parse_check_line(stdout: &[u8]) -> Result<CheckLine, String> {
    let text = single_line(stdout)?;
    let line: CheckLine = serde_json::from_str(text)
        .map_err(|error| printable_line(format!("its line isn't a check line: {error}").as_bytes()))?;
    if line.format_version != FILE_FORMAT_VERSION {
        return Err(format!("its line has format_version {}", line.format_version));
    }
    if !line.python_version.starts_with(CHECK_PYTHON_PREFIX) {
        return Err(format!(
            "it runs Python {}, not {PYTHON_VERSION}",
            printable_line(line.python_version.as_bytes())
        ));
    }
    if ![CHECK_BACKEND_CPU, CHECK_BACKEND_CUDA, CHECK_BACKEND_ROCM].contains(&line.backend.as_str()) {
        return Err(format!(
            "its backend {} isn't cpu, cuda or rocm",
            printable_line(line.backend.as_bytes())
        ));
    }
    if line.visible_devices.len() > CHECK_MAX_DEVICES {
        return Err(format!("it lists more than {CHECK_MAX_DEVICES} devices"));
    }
    let mut texts: Vec<&String> = vec![&line.python_version, &line.torch_version, &line.backend_version];
    texts.extend(line.visible_devices.iter());
    if texts
        .iter()
        .any(|text| text.chars().count() > CHECK_TEXT_MAX_CHARACTERS || has_control(text))
    {
        return Err("a value of its line is too long or holds control characters".to_string());
    }
    Ok(line)
}

/// A control character or a hidden format character: neither belongs in a value the node shows.
fn has_control(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() || is_hidden_character(character))
}

/// The output as one line of UTF-8: one trailing newline allowed, no other.
fn single_line(stdout: &[u8]) -> Result<&str, String> {
    let text = std::str::from_utf8(stdout).map_err(|_| "its output isn't UTF-8".to_string())?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() || line.contains('\n') || line.contains('\r') {
        return Err("its output isn't exactly one line".to_string());
    }
    Ok(line)
}

/// A CUDA or ROCm environment whose torch can't see a GPU fails its check (platform flow 1.3).
fn check_backend(environment_id: &str, line: &CheckLine) -> Result<(), String> {
    let expected = match environment_id {
        CUDA13_ENVIRONMENT | CUDA126_ENVIRONMENT => CHECK_BACKEND_CUDA,
        ROCM_ENVIRONMENT => CHECK_BACKEND_ROCM,
        _ => CHECK_BACKEND_CPU,
    };
    if line.backend != expected {
        return Err(format!("torch is built for {}, not {expected}", line.backend));
    }
    if expected != CHECK_BACKEND_CPU && line.visible_devices.is_empty() {
        return Err("torch sees no GPU".to_string());
    }
    Ok(())
}

// ---- The marker ----

fn ready_marker_of(plan: &EnvironmentPlan, check: &CheckLine) -> ReadyMarker {
    ReadyMarker {
        format_version: FILE_FORMAT_VERSION,
        lock_hash: plan.lock_hash.clone(),
        python_version: check.python_version.clone(),
        torch_version: check.torch_version.clone(),
        backend: check.backend.clone(),
    }
}

/// The marker, when it can be read, has this format and holds `lock_hash`; anything else counts as none.
fn read_ready_marker(folder: &Path, lock_hash: &str) -> Option<ReadyMarker> {
    let marker = read_marker_file(folder)?;
    (marker.lock_hash == lock_hash).then_some(marker)
}

/// The folder's marker when it is a regular file of this format, whatever lock it names.
fn read_marker_file(folder: &Path) -> Option<ReadyMarker> {
    let text = read_small_file(&folder.join(READY_MARKER_FILE))?;
    let marker: ReadyMarker = serde_json::from_str(&text).ok()?;
    (marker.format_version == FILE_FORMAT_VERSION).then_some(marker)
}

/// Written last: a temporary file, synced, renamed over the marker, then the folder synced, so a crash leaves either
/// no marker or a whole one.
fn write_ready_marker(folder: &Path, marker: &ReadyMarker) -> Result<(), String> {
    let text = serde_json::to_string(marker).map_err(|error| error.to_string())?;
    write_file_atomically(
        &folder.join(READY_MARKER_FILE),
        &folder.join(READY_MARKER_TEMPORARY_FILE),
        text.as_bytes(),
    )
}

/// The temporary file is created new: whatever a crash left at its name, a file or a link, is removed first and never
/// followed, so the write can't land somewhere else.
fn write_file_atomically(path: &Path, temporary: &Path, bytes: &[u8]) -> Result<(), String> {
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let describe = |error: std::io::Error| format!("{} can't be written: {error}", path.display());
    std::fs::create_dir_all(folder).map_err(describe)?;
    match std::fs::remove_file(temporary) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(describe(error)),
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)
        .map_err(describe)?;
    file.write_all(bytes).map_err(describe)?;
    file.sync_all().map_err(describe)?;
    drop(file);
    std::fs::rename(temporary, path).map_err(describe)?;
    sync_folder(folder).map_err(describe)
}

/// A rename is durable once its folder is synced. Windows can't open a folder as a file, and NTFS journals the rename.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::File::open(folder)?.sync_all()
}

#[cfg(not(unix))]
fn sync_folder(_folder: &Path) -> std::io::Result<()> {
    Ok(())
}

fn read_small_file(path: &Path) -> Option<String> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > SMALL_FILE_MAX_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

// ---- Info and progress ----

async fn environment_info(plan: &EnvironmentPlan, marker: &ReadyMarker) -> EnvironmentInfo {
    let folder = plan.folder.clone();
    let size_bytes = tokio::task::spawn_blocking(move || folder_size(&folder))
        .await
        .unwrap_or(0);
    EnvironmentInfo {
        environment_id: plan.environment_id.clone(),
        lock_hash: plan.lock_hash.clone(),
        path: path_text(&plan.folder),
        python_version: marker.python_version.clone(),
        torch_version: marker.torch_version.clone(),
        size_bytes,
        ready: true,
        expected_download_bytes: plan.expected_download_bytes,
    }
}

/// The bytes of every file under `folder`, links not followed.
fn folder_size(folder: &Path) -> u64 {
    let mut total: u64 = 0;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if metadata.is_dir() {
                folders.push(entry.path());
            } else {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}

/// Offers one progress item without waiting: Ok(false) when the channel was full and it was dropped; a caller that
/// stopped listening ends the ensure.
fn offer_progress(
    progress: &mpsc::Sender<EnvironmentProgress>,
    plan: &EnvironmentPlan,
    state: &str,
    message: &str,
) -> Result<bool, NodeError> {
    match progress.try_send(progress_item(plan, state, 0.0, message)) {
        Ok(()) => Ok(true),
        Err(mpsc::error::TrySendError::Full(_)) => Ok(false),
        Err(mpsc::error::TrySendError::Closed(_)) => Err(sync_failed(plan, "the caller stopped listening")),
    }
}

/// Sends one progress item; a caller that stopped listening ends the ensure.
async fn send_progress(
    progress: &mpsc::Sender<EnvironmentProgress>,
    plan: &EnvironmentPlan,
    state: &str,
    fraction: f32,
    message: &str,
) -> Result<(), NodeError> {
    progress
        .send(progress_item(plan, state, fraction, message))
        .await
        .map_err(|_| sync_failed(plan, "the caller stopped listening"))
}

fn progress_item(plan: &EnvironmentPlan, state: &str, fraction: f32, message: &str) -> EnvironmentProgress {
    EnvironmentProgress {
        environment_id: plan.environment_id.clone(),
        state: state.to_string(),
        fraction,
        message: message.to_string(),
        diagnostic: None,
    }
}

fn sync_failed(plan: &EnvironmentPlan, reason: &str) -> NodeError {
    NodeError::EnvironmentSyncFailed {
        environment_id: plan.environment_id.clone(),
        reason: bounded_text(reason),
    }
}

fn not_provided(state: &NodeState, capability: &str) -> NodeError {
    NodeError::CapabilityMissing {
        node_id: state.node_id.clone(),
        capability: capability.to_string(),
    }
}

// ---- Fuzz entry (ADR-0037) ----

/// The readers of untrusted environment output, as one entry point for the `environment_output` fuzz target
/// (contracts 12.5). The first byte picks a reader and the rest is its input: a uv line (made printable, then given a
/// step), a check's stdout, or a bounded line read. Whatever arrives must never panic a reader, and what a reader
/// returns must keep its promise. Returns the first broken promise.
pub fn check_environment_output(input: &[u8]) -> Result<(), String> {
    let Some((reader, body)) = input.split_first() else {
        return Ok(());
    };
    match reader % ENVIRONMENT_OUTPUT_READERS {
        0 => check_uv_line_reader(body),
        1 => check_check_line_reader(body),
        _ => check_bounded_line_reader(body),
    }
}

fn check_uv_line_reader(body: &[u8]) -> Result<(), String> {
    let line = printable_line(body);
    if line.chars().count() > MESSAGE_MAX_CHARACTERS {
        return Err(format!("a printable line is {} characters long", line.chars().count()));
    }
    if has_control(&line) {
        return Err("a printable line holds a control or hidden character".to_string());
    }
    let _ = uv_line_step(&line);
    Ok(())
}

fn check_check_line_reader(body: &[u8]) -> Result<(), String> {
    for exited_zero in [true, false] {
        match read_check_result(body, exited_zero) {
            Ok(line) => {
                let values = [&line.python_version, &line.torch_version, &line.backend_version];
                if values
                    .iter()
                    .any(|value| value.chars().count() > CHECK_TEXT_MAX_CHARACTERS)
                {
                    return Err("an accepted check line holds a value over the limit".to_string());
                }
                if line.visible_devices.len() > CHECK_MAX_DEVICES {
                    return Err("an accepted check line lists too many devices".to_string());
                }
            }
            Err(reason) if reason.chars().count() > MESSAGE_MAX_CHARACTERS || has_control(&reason) => {
                return Err("a check failure's reason isn't one bounded printable line".to_string());
            }
            Err(_) => {}
        }
    }
    Ok(())
}

fn check_bounded_line_reader(body: &[u8]) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| error.to_string())?;
    let limit = 16;
    runtime.block_on(async {
        let mut reader = BufReader::with_capacity(7, body);
        while let Some(line) = read_bounded_line(&mut reader, limit)
            .await
            .map_err(|error| error.to_string())?
        {
            if line.len() > limit || line.contains(&b'\n') {
                return Err("a bounded line is too long or holds a newline".to_string());
            }
        }
        Ok(())
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn gpu(index: u32, vendor: &str, architecture: &str, driver: &str) -> GpuInfo {
        GpuInfo {
            index,
            name: format!("{vendor} {architecture}"),
            architecture: architecture.to_string(),
            vram_bytes: 0,
            vendor: vendor.to_string(),
            driver_version: driver.to_string(),
        }
    }

    fn profile(gpus: Vec<GpuInfo>) -> HardwareProfile {
        HardwareProfile {
            gpus,
            ..HardwareProfile::default()
        }
    }

    fn rocm_targets() -> Vec<String> {
        vec!["gfx1100".to_string(), "gfx1201".to_string()]
    }

    fn codes(choice: &EnvironmentChoice) -> Vec<&str> {
        choice.reasons.iter().map(|reason| reason.code.as_str()).collect()
    }

    // The acceptance rows of the pick table (plan M2-16): sm_120 → cuda13, sm_61 → cuda126, gfx1036 → cpu with the
    // reason. The node never sets HSA_OVERRIDE_GFX_VERSION to make an unlisted chip pass as a listed one.
    #[test]
    fn the_pick_table() {
        let sm_120 = pick_environment_id(&profile(vec![gpu(0, "nvidia", "sm_120", "595.91.07")]), &rocm_targets());
        assert_eq!(sm_120.environment_id, "cuda13");
        assert!(sm_120.reasons.is_empty(), "{:?}", sm_120.reasons);

        let sm_61 = pick_environment_id(&profile(vec![gpu(0, "nvidia", "sm_61", "595.91.07")]), &rocm_targets());
        assert_eq!(sm_61.environment_id, "cuda126");

        let gfx1036 = pick_environment_id(&profile(vec![gpu(0, "amd", "gfx1036", "")]), &rocm_targets());
        assert_eq!(gfx1036.environment_id, "cpu");
        assert_eq!(codes(&gfx1036), ["RRS-H4004"]);
        assert!(
            gfx1036.reasons[0].message.contains("gfx1036"),
            "{}",
            gfx1036.reasons[0].message
        );
        assert!(
            gfx1036.reasons[0].message.contains("rocm"),
            "{}",
            gfx1036.reasons[0].message
        );
        assert!(!usable_environment_ids(&gfx1036).contains(&"rocm".to_string()));
    }

    #[test]
    fn the_other_rows_of_the_table() {
        let listed_amd = pick_environment_id(&profile(vec![gpu(0, "amd", "gfx1100", "")]), &rocm_targets());
        assert_eq!(listed_amd.environment_id, "rocm");
        let old_driver = pick_environment_id(&profile(vec![gpu(0, "nvidia", "sm_120", "570.10")]), &rocm_targets());
        assert_eq!(old_driver.environment_id, "cuda126");
        assert_eq!(codes(&old_driver), ["RRS-H4001"]);
        assert!(old_driver.reasons[0].message.contains("570.10"));
        let no_gpu = pick_environment_id(&profile(Vec::new()), &rocm_targets());
        assert_eq!(no_gpu.environment_id, "cpu");
        assert_eq!(codes(&no_gpu), ["RRS-H0001"]);
        let sm_75 = pick_environment_id(&profile(vec![gpu(0, "nvidia", "sm_75", "580.0")]), &rocm_targets());
        assert_eq!(sm_75.environment_id, "cuda13");
        let unreadable_driver = pick_environment_id(&profile(vec![gpu(0, "nvidia", "sm_120", "")]), &rocm_targets());
        assert_eq!(unreadable_driver.environment_id, "cuda126");
        assert!(
            unreadable_driver.reasons[0].message.contains("driver version unknown"),
            "{:?}",
            unreadable_driver
        );
    }

    // The owner's box: NVIDIA wins, and the iGPU is named as unused. A box with both NVIDIA generations runs cuda13 on
    // the newer one and says the older one isn't used.
    #[test]
    fn mixed_boxes_take_the_newest_nvidia_environment_and_name_the_unused_gpus() {
        let owner = profile(vec![
            gpu(0, "nvidia", "sm_120", "595.91.07"),
            gpu(1, "nvidia", "sm_86", "595.91.07"),
            gpu(0, "amd", "gfx1036", ""),
        ]);
        let choice = pick_environment_id(&owner, &rocm_targets());
        assert_eq!(choice.environment_id, "cuda13");
        assert_eq!(codes(&choice), ["RRS-H4004"]);
        let generations = profile(vec![
            gpu(0, "nvidia", "sm_120", "595.1"),
            gpu(1, "nvidia", "sm_61", "595.1"),
        ]);
        let choice = pick_environment_id(&generations, &rocm_targets());
        assert_eq!(choice.environment_id, "cuda13");
        assert!(choice.reasons[0].message.contains("sm_61"));
        let unreadable = pick_environment_id(&profile(vec![gpu(0, "nvidia", "", "")]), &rocm_targets());
        assert_eq!(unreadable.environment_id, "cpu");
        assert_eq!(codes(&unreadable), ["RRS-H4004"]);
    }

    #[test]
    fn compute_capabilities_and_drivers_read_their_numbers() {
        assert_eq!(compute_capability("sm_120"), Some((12, 0)));
        assert_eq!(compute_capability("sm_75"), Some((7, 5)));
        assert_eq!(compute_capability("sm_61"), Some((6, 1)));
        assert_eq!(compute_capability("sm_"), None);
        assert_eq!(compute_capability("gfx1100"), None);
        assert_eq!(compute_capability("sm_7x"), None);
        assert_eq!(driver_major("595.91.07"), Some(595));
        assert_eq!(driver_major(""), None);
    }

    #[test]
    fn only_plain_ids_and_whole_lock_hashes_reach_a_path() {
        for good in ["cpu", "cuda13", "rocm-gfx1100", "a_b"] {
            assert!(is_valid_environment_id(good), "{good}");
        }
        for bad in [
            "",
            "..",
            "../cpu",
            "cpu/x",
            "cpu\\x",
            "/cpu",
            "Cpu",
            "-cpu",
            "c:",
            &"a".repeat(65),
        ] {
            assert!(!is_valid_environment_id(bad), "{bad}");
        }
        let hash = format!("blake3:{}", "0123456789abcdef".repeat(4));
        assert_eq!(lock_hash12(&hash).unwrap(), "0123456789ab");
        assert_eq!(lock_hash12("blake3:../../../etc"), None);
        assert_eq!(lock_hash12(&hash.to_uppercase()), None);
        assert_eq!(lock_hash12(&format!("{hash}0")), None);
        assert_eq!(lock_hash12(&format!("sha256:{}", "0".repeat(64))), None);
    }

    // uv's environment is built from an allowlist: HSA_OVERRIDE_GFX_VERSION and the user's own UV_* never reach it.
    #[test]
    fn uv_gets_only_the_allowlisted_variables_and_layout_7_6s() {
        let node = vec![
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("HSA_OVERRIDE_GFX_VERSION".to_string(), "11.0.0".to_string()),
            ("UV_INDEX_URL".to_string(), "https://elsewhere.example".to_string()),
            ("HF_TOKEN".to_string(), "hf_secret".to_string()),
            ("XDG_CONFIG_HOME".to_string(), "/home/u/.config".to_string()),
        ];
        let paths = DataPaths {
            config: PathBuf::from("/r/config"),
            data: PathBuf::from("/r/data"),
            cache: PathBuf::from("/r/cache"),
            state: PathBuf::from("/r/state"),
            runtime: PathBuf::from("/r/run"),
        };
        let variables = uv_variables(&node, &paths, Path::new("/r/data/envs/cpu-0123456789ab"));
        let names: Vec<&str> = variables.iter().map(|(name, _)| name.as_str()).collect();
        assert!(!names.contains(&"HSA_OVERRIDE_GFX_VERSION"));
        assert!(!names.contains(&"UV_INDEX_URL"));
        assert!(!names.contains(&"HF_TOKEN"));
        let value = |name: &str| {
            variables
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("UV_PROJECT_ENVIRONMENT"), Some("/r/data/envs/cpu-0123456789ab"));
        assert_eq!(value("UV_CACHE_DIR"), Some("/r/cache/uv"));
        assert_eq!(value("UV_PYTHON"), Some("3.12"));
        assert_eq!(value("UV_PYTHON_PREFERENCE"), Some("only-managed"));
        assert_eq!(value("UV_PYTHON_INSTALL_DIR"), Some("/r/data/python"));
        assert_eq!(value("UV_NO_CONFIG"), Some("1"));
        assert_eq!(value("PATH"), Some("/usr/bin"));
        assert_eq!(value("XDG_CONFIG_HOME"), Some("/home/u/.config"));
    }

    #[test]
    fn uv_lines_name_their_step() {
        assert_eq!(uv_line_step("Resolved 53 packages in 4ms"), Some("resolving"));
        assert_eq!(uv_line_step("Downloading torch (870.1MiB)"), Some("downloading"));
        assert_eq!(uv_line_step("Prepared 53 packages in 33.1s"), Some("downloading"));
        assert_eq!(uv_line_step("Installed 53 packages in 1.2s"), Some("installing"));
        assert_eq!(uv_line_step(" + torch==2.14.1+cpu"), Some("installing"));
        assert_eq!(uv_line_step("warning: something"), None);
        assert_eq!(uv_line_step(""), None);
    }

    #[test]
    fn untrusted_text_becomes_one_bounded_printable_line() {
        assert_eq!(printable_line(b"\x1b[31mred\x1b[0m text\r\n"), "red text");
        assert_eq!(printable_line(b"a\x07b\tc\x00d"), "a b c d");
        assert_eq!(printable_line(&[0xff, b'o', b'k']), "\u{fffd}ok");
        assert_eq!(
            printable_line("x".repeat(5000).as_bytes()).chars().count(),
            MESSAGE_MAX_CHARACTERS
        );
    }

    // Bidi overrides and zero-width characters (category Cf) would reorder or hide what a user reads: dropped from a
    // progress line, and refused in a check line's values.
    #[test]
    fn hidden_format_characters_never_reach_a_message() {
        assert_eq!(
            printable_line("Installed \u{202E}cpt.exe\u{202C}".as_bytes()),
            "Installed cpt.exe"
        );
        assert_eq!(printable_line("to\u{200B}rch \u{FEFF}2.14".as_bytes()), "torch 2.14");
        assert_eq!(printable_line("\u{2066}a\u{2069}\u{061C}b".as_bytes()), "ab");
        let line = r#"{"format_version": 1, "python_version": "3.12.3", "torch_version": "2.14.1\u202e", "backend": "cpu", "backend_version": "", "visible_devices": []}"#;
        assert!(parse_check_line(line.as_bytes()).is_err());
    }

    // B1 (review round 1): a sync record makes the node kill a group only when its pid is above 1, leads its own
    // group, and that group isn't the node's. Nothing here signals anything: the rule is a pure function.
    #[test]
    fn a_sync_record_never_names_pid_1_a_member_or_the_nodes_own_group() {
        let record = |pid: u32, process_group_id: u32| SyncRecord {
            format_version: FILE_FORMAT_VERSION,
            pid,
            process_group_id,
            start_ticks: 12345,
            boot_id: "boot".to_string(),
        };
        let node_group = Some(4000);
        assert!(sync_record_target(&record(5000, 5000), node_group).is_some());
        assert_eq!(sync_record_target(&record(1, 1), node_group), None, "pid 1: kill -- -1");
        assert_eq!(sync_record_target(&record(1, 0), node_group), None, "group 0: kill(0)");
        assert_eq!(sync_record_target(&record(0, 0), node_group), None);
        assert_eq!(
            sync_record_target(&record(5001, 5000), node_group),
            None,
            "not its group's leader"
        );
        assert_eq!(
            sync_record_target(&record(4000, 4000), node_group),
            None,
            "the node's own group"
        );
        assert_eq!(
            sync_record_target(&record(5000, 5000), None),
            None,
            "the node's group unknown"
        );
        let target = sync_record_target(&record(5000, 5000), node_group).unwrap();
        assert_eq!((target.pid, target.start_ticks), (5000, 12345));
    }

    fn temporary_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rnenvunit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn marker_text(lock_hash12: &str) -> String {
        format!(
            r#"{{"format_version": 1, "lock_hash": "blake3:{lock_hash12}{}", "python_version": "3.12.3", "torch_version": "2.14.1+cpu", "backend": "cpu"}}"#,
            "0".repeat(52)
        )
    }

    // B2 (review round 1), changed by M2-19 part B (contracts 4.4, "Which folder runs an id's jobs"): a uv-named folder
    // is never a named environment, not even with its own complete marker, since the node's own uv folder of the
    // bundle's current lock is found by `ready_environment_folder` and any other holds an older bundle's packages. A
    // developer's folder is taken as it is.
    #[test]
    fn a_uv_named_folder_is_never_a_named_environment_even_with_its_own_marker() {
        let envs = temporary_folder("named");
        let folder = |name: &str| {
            let path = envs.join(name);
            std::fs::create_dir_all(&path).unwrap();
            path
        };
        assert!(is_usable_named_environment(&folder("cpu-dev")));
        assert!(
            is_usable_named_environment(&folder("cpu-0123456789abc")),
            "13 digits: not a uv name"
        );
        assert!(
            is_usable_named_environment(&folder("cpu-0123456789AB")),
            "upper-case hex: not a uv name"
        );
        let unmarked = folder("cpu-aaaaaaaaaaaa");
        assert!(!is_usable_named_environment(&unmarked));
        let marked = folder("cpu-0123456789ab");
        std::fs::write(marked.join(READY_MARKER_FILE), marker_text("0123456789ab")).unwrap();
        assert!(
            !is_usable_named_environment(&marked),
            "an older lock's uv folder never runs a job"
        );
        let other_lock = folder("cuda13-ffffffffffff");
        std::fs::write(other_lock.join(READY_MARKER_FILE), marker_text("0123456789ab")).unwrap();
        assert!(!is_usable_named_environment(&other_lock));
        let damaged = folder("rocm-bbbbbbbbbbbb");
        std::fs::write(damaged.join(READY_MARKER_FILE), "not json").unwrap();
        assert!(!is_usable_named_environment(&damaged));
        let _ = std::fs::remove_dir_all(&envs);
    }

    // M2-19 part B (contracts 4.4): of several developer-named folders of one id, the first by name as bytes runs its
    // jobs, whatever order the starter named them in; a uv-shaped one and another id's are never picked.
    #[test]
    fn the_first_developer_folder_by_name_runs_an_ids_jobs() {
        let named = |id: &str, path: &str| JobEnvironment {
            environment_id: id.to_string(),
            folder: PathBuf::from(path),
        };
        let environments = vec![
            named("cpu", "/data/envs/cpu-zeta"),
            named("cpu", "/data/envs/cpu-0123456789ab"),
            named("cpu", "/other/cpu-Dev"),
            named("cpu", "/data/envs/cpu-dev"),
            named("rocm", "/data/envs/cpu-alpha"),
        ];
        assert_eq!(
            developer_folder(&environments, "cpu"),
            Some(PathBuf::from("/other/cpu-Dev")),
            "'D' sorts before 'd' and 'z'; the folder's parent doesn't count"
        );
        assert_eq!(developer_folder(&environments, "cuda13"), None);
        let only_uv = vec![named("cpu", "/data/envs/cpu-0123456789ab")];
        assert_eq!(developer_folder(&only_uv, "cpu"), None);
    }

    // N14 (review round 1): a link left at the temporary marker's name is removed, never followed.
    #[cfg(unix)]
    #[test]
    fn the_temporary_marker_never_follows_a_link() {
        let folder = temporary_folder("marker-link");
        let elsewhere = folder.join("elsewhere.txt");
        std::fs::write(&elsewhere, "untouched").unwrap();
        let environment = folder.join("cpu-0123456789ab");
        std::fs::create_dir_all(&environment).unwrap();
        std::os::unix::fs::symlink(&elsewhere, environment.join(READY_MARKER_TEMPORARY_FILE)).unwrap();
        let marker: ReadyMarker = serde_json::from_str(&marker_text("0123456789ab")).unwrap();
        write_ready_marker(&environment, &marker).unwrap();
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "untouched");
        assert_eq!(read_marker_file(&environment), Some(marker));
        assert!(!environment.join(READY_MARKER_TEMPORARY_FILE).exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn uv_failures_get_their_codes() {
        let plan = test_plan();
        let tail = |line: &str| vec!["Resolved 3 packages".to_string(), line.to_string()];
        let hash = uv_failure(&plan, &tail("error: Hash mismatch for `torch==2.14.1`"), "exit 2");
        assert_eq!(
            hash,
            NodeError::EnvironmentPackageHashMismatch {
                package: "torch==2.14.1".to_string()
            }
        );
        let disk = uv_failure(
            &plan,
            &tail("error: failed to write: No space left on device (os error 28)"),
            "x",
        );
        assert_eq!(disk.code(), "RRS-S3002");
        let platform = "error: Distribution `torch==2.14.1` can't be installed because it doesn't have a source \
                        distribution or wheel for the current platform";
        assert_eq!(uv_failure(&plan, &tail(platform), "x").code(), "RRS-H2002");
        let other = uv_failure(&plan, &tail("error: Failed to fetch: connection refused"), "x");
        assert_eq!(other.code(), "RRS-H2004");
        assert_eq!(uv_failure(&plan, &[], "exit status: 2").code(), "RRS-H2004");
    }

    fn test_plan() -> EnvironmentPlan {
        EnvironmentPlan {
            environment_id: "cpu".to_string(),
            lock_hash: format!("blake3:{}", "0".repeat(64)),
            project_folder: PathBuf::from("/b/envs/cpu"),
            folder: PathBuf::from("/r/data/envs/cpu-000000000000"),
            sync_record: PathBuf::from("/r/data/node/environment-syncs/cpu-000000000000.json"),
            expected_download_bytes: 0,
        }
    }

    const GOOD_LINE: &str = r#"{"format_version": 1, "python_version": "3.12.3", "torch_version": "2.14.1+cpu", "backend": "cpu", "backend_version": "", "visible_devices": []}"#;

    #[test]
    fn the_check_line_is_read_strictly() {
        let line = parse_check_line(format!("{GOOD_LINE}\n").as_bytes()).unwrap();
        assert_eq!(line.torch_version, "2.14.1+cpu");
        let refused = [
            String::new(),
            format!("{GOOD_LINE}\n{GOOD_LINE}\n"),
            format!("noise\n{GOOD_LINE}"),
            GOOD_LINE.replace("\"visible_devices\": []", "\"visible_devices\": [], \"extra\": 1"),
            GOOD_LINE.replace("\"backend_version\": \"\", ", ""),
            GOOD_LINE.replace("\"format_version\": 1", "\"format_version\": 2"),
            GOOD_LINE.replace("3.12.3", "3.13.1"),
            GOOD_LINE.replace("\"backend\": \"cpu\"", "\"backend\": \"metal\""),
            GOOD_LINE.replace("2.14.1+cpu", &"x".repeat(201)),
            GOOD_LINE.replace("2.14.1+cpu", "2.14\\u0007"),
        ];
        for text in refused {
            assert!(parse_check_line(text.as_bytes()).is_err(), "accepted {text:?}");
        }
        let devices: Vec<String> = (0..65).map(|index| format!("\"gpu {index}\"")).collect();
        let many = GOOD_LINE.replace(
            "\"visible_devices\": []",
            &format!("\"visible_devices\": [{}]", devices.join(",")),
        );
        assert!(parse_check_line(many.as_bytes()).is_err());
    }

    #[test]
    fn a_failed_check_gives_its_reason_or_says_it_gave_none() {
        let reason = read_check_result(
            b"{\"format_version\": 1, \"error\": \"ImportError: libcuda\\nmore\"}\n",
            false,
        );
        assert_eq!(reason.unwrap_err(), "ImportError: libcuda more");
        let none = read_check_result(b"Traceback (most recent call last):\n", false);
        assert_eq!(none.unwrap_err(), "it failed without a check line");
        assert!(read_check_result(GOOD_LINE.as_bytes(), false).is_err());
    }

    #[test]
    fn a_gpu_environment_whose_torch_sees_no_gpu_fails_its_check() {
        let cpu_line = parse_check_line(GOOD_LINE.as_bytes()).unwrap();
        assert!(check_backend("cpu", &cpu_line).is_ok());
        assert!(check_backend("cuda13", &cpu_line).is_err());
        let blind = CheckLine {
            backend: "cuda".to_string(),
            backend_version: "13.0".to_string(),
            ..cpu_line
        };
        assert_eq!(check_backend("cuda13", &blind).unwrap_err(), "torch sees no GPU");
    }

    #[tokio::test]
    async fn a_long_line_is_cut_and_the_next_one_read_whole() {
        let input = format!("{}\nnext\nlast", "a".repeat(10_000));
        let mut reader = BufReader::with_capacity(64, input.as_bytes());
        let first = read_bounded_line(&mut reader, 100).await.unwrap().unwrap();
        assert_eq!(first.len(), 100);
        assert_eq!(read_bounded_line(&mut reader, 100).await.unwrap().unwrap(), b"next");
        assert_eq!(read_bounded_line(&mut reader, 100).await.unwrap().unwrap(), b"last");
        assert_eq!(read_bounded_line(&mut reader, 100).await.unwrap(), None);
    }

    #[test]
    fn unmeasured_environments_are_checked_against_the_largest_measured_lock() {
        let catalog: EnvironmentCatalog = serde_json::from_str(
            r#"{"environments": {
                "cpu": {"lock": "l", "expected_download_gib": 0.74},
                "cuda13": {"lock": "l", "expected_download_gib": 5.15},
                "cuda126": {"lock": "l", "expected_download_gib": null},
                "rocm": {"lock": null, "expected_download_gib": 16.47}}}"#,
        )
        .unwrap();
        assert_eq!(expected_download_bytes(&catalog, "cpu"), gib_to_bytes(0.74));
        assert_eq!(expected_download_bytes(&catalog, "cuda126"), gib_to_bytes(5.15));
        assert_eq!(gib_to_bytes(1.0), 1024 * 1024 * 1024);
        assert_eq!(gib_to_bytes(f64::NAN), 0);
    }

    // The pin is compiled in for every target the release ships, and its version is the one the projects require.
    #[test]
    fn uv_json_pins_the_required_uv_for_this_target() {
        let pins: serde_json::Value = serde_json::from_str(UV_PINS).unwrap();
        let version = pins["version"].as_str().unwrap();
        let required = include_str!("../../../python/envs/cpu/pyproject.toml");
        assert!(
            required.contains(&format!("required-version = \"=={version}\"")),
            "uv.json says {version}"
        );
        let hash = pinned_uv_sha256(build_target());
        if !build_target().is_empty() {
            assert_eq!(hash.len(), 64, "{hash}");
        }
        assert_eq!(pinned_uv_sha256("riscv64gc-unknown-linux-gnu"), "");
    }

    #[test]
    fn the_shipped_environment_list_reads() {
        let catalog: EnvironmentCatalog =
            serde_json::from_str(include_str!("../../../python/envs/environments.json")).unwrap();
        assert!(catalog.environments["cpu"].lock.is_some());
        assert!(supported_amd_targets(&catalog).contains(&"gfx1100".to_string()));
        assert!(!supported_amd_targets(&catalog).contains(&"gfx1036".to_string()));
    }

    #[test]
    fn the_fuzz_entry_holds_its_promises_on_a_few_inputs() {
        let mut inputs: Vec<Vec<u8>> = vec![Vec::new(), vec![0], vec![1], vec![2]];
        for reader in 0..3_u8 {
            let mut good = vec![reader];
            good.extend_from_slice(GOOD_LINE.as_bytes());
            inputs.push(good);
            let mut noisy = vec![reader];
            noisy.extend_from_slice(b"\x1b[1m\xff\n\n\r\x00 + torch==1\n");
            noisy.extend(std::iter::repeat_n(b'z', 3000));
            inputs.push(noisy);
        }
        for input in inputs {
            assert_eq!(check_environment_output(&input), Ok(()), "{input:?}");
        }
    }
}
