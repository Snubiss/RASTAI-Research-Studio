//! `<data>/node/hardware_profile.json` and the self-test verdicts of the live profile (contracts 4.4, "The
//! `doctor_selftest` job"; 8.1; 15.8).
//!
//! - **The file is a cache, never a second source.** The node writes it only when it applies a self-test's verdicts
//!   (jobs/self_test.rs), and reads it once, at start, to keep the verdicts that are still current. `GetHardware` and
//!   `Handshake` return the live profile in `NodeState.hardware`.
//! - **Atomic, private write.** `hardware_profile.json.tmp` is created new with mode 0600 (a leftover is removed
//!   first), written, fsynced, renamed over the file, then the folder is fsynced.
//! - **A capped, strict read.** At most `HARDWARE_PROFILE_MAX_BYTES` through `read_json`; a file that is missing, too
//!   large, not this shape or of another `format_version` counts as no self-test. One that exists but is ignored is
//!   logged with `RRS-S0006`; the node still starts.
//! - **Staleness, at start only.** The verdicts are kept when the GPUs (index, name, architecture, VRAM, vendor), the
//!   driver version and the backend equal the new detection's, and the picked environment's id and lock hash equal
//!   the file's `self_test` section's (the lock hash is empty for a developer-named folder).
//! - **Merging is per GPU.** A GPU with a new verdict takes it; one without keeps its old one. Every detected GPU the
//!   environment pick can't use has the pick's own `RRS-H4004` verdict, `usable` false.
//! - **Which GPUs run jobs.** Only a GPU whose verdict is `usable`; `gpu_refusal_reason` names why another isn't
//!   (`failed`, `unsupported` or `not_tested`, the `{reason}` of `RRS-H1005`).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rastai_core::proto_json::{hardware_profile_from_json, hardware_profile_to_json};
use rastai_core::wire::{diagnostic_from_proto, diagnostic_to_proto};
use rastai_diag::diagnostic::diagnostic;
use rastai_diag::logger::log_diagnostic;
use rastai_formats::json::reader::read_json;
use rastai_formats::limits::ImportLimits;
use rastai_proto::common::v1::{GpuInfo, HardwareProfile, SelfTestVerdict};
use serde_json::{Map, Value, json};

use crate::environments::{EnvironmentChoice, environment_vendor};

/// The largest `hardware_profile.json` the node reads (contracts 15.10).
pub const HARDWARE_PROFILE_MAX_BYTES: u64 = 1024 * 1024;
const FORMAT_VERSION: u64 = 1;
const TEMPORARY_SUFFIX: &str = ".tmp";
/// Only the user may read it, like `job.json`.
#[cfg(unix)]
const PROFILE_FILE_MODE: u32 = 0o600;
const CODE_UNREADABLE: &str = "RRS-S0006";
const CODE_NO_USABLE_GPU: &str = "RRS-H0001";
/// The pick's own verdict for a GPU it can't use.
pub const CODE_UNSUPPORTED_GPU: &str = "RRS-H4004";
/// `RRS-H1005`'s `{reason}` words (contracts 4.4).
pub const REASON_FAILED: &str = "failed";
pub const REASON_UNSUPPORTED: &str = "unsupported";
pub const REASON_NOT_TESTED: &str = "not_tested";

/// The file's `self_test` section: the last applied job, the environment its verdicts were made in, and the
/// fingerprint from its started record (already protobuf JSON).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SelfTestSection {
    pub job_id: String,
    pub run_id: String,
    pub environment_id: String,
    pub environment_lock_hash: String,
    pub gpu_indices: Vec<u32>,
    pub fingerprint: Value,
}

/// What the node found at start.
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileFile {
    Missing,
    /// The file exists but counts as no self-test; the reason is logged with `RRS-S0006`.
    Ignored(String),
    /// Boxed: a profile and its section are far bigger than the other variants (clippy's large_enum_variant).
    Read(Box<ReadProfile>),
}

/// A file that was read whole: the profile it holds and its `self_test` section.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadProfile {
    pub hardware: HardwareProfile,
    pub section: SelfTestSection,
}

/// The environment the node's pick runs in now: its id, and the lock hash (empty for a developer-named folder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentPick {
    pub environment_id: String,
    pub lock_hash: String,
}

/// `hardware_profile.json.tmp` beside the file.
fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(TEMPORARY_SUFFIX);
    PathBuf::from(name)
}

// ---- Writing ----

/// Writes the file atomically (see the top). The error says which step failed.
pub fn write_hardware_profile_file(
    path: &Path,
    hardware: &HardwareProfile,
    section: &SelfTestSection,
) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&profile_file_json(hardware, section))
        .map_err(|error| format!("the hardware profile couldn't be written as JSON: {error}"))?;
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(|error| failed_step("create the folder of", folder, &error))?;
    let temporary = temporary_path(path);
    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(failed_step("remove the leftover", &temporary, &error));
    }
    write_new_private_file(&temporary, &bytes)?;
    fs::rename(&temporary, path).map_err(|error| failed_step("rename over", path, &error))?;
    sync_folder(folder);
    Ok(())
}

fn profile_file_json(hardware: &HardwareProfile, section: &SelfTestSection) -> Value {
    json!({
        "format_version": FORMAT_VERSION,
        "hardware": hardware_profile_to_json(hardware),
        "self_test": {
            "job_id": section.job_id,
            "run_id": section.run_id,
            "environment_id": section.environment_id,
            "environment_lock_hash": section.environment_lock_hash,
            "gpu_indices": section.gpu_indices,
            "fingerprint": section.fingerprint,
        },
    })
}

fn write_new_private_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = create_new_private_file(path).map_err(|error| failed_step("create", path, &error))?;
    file.write_all(bytes)
        .map_err(|error| failed_step("write", path, &error))?;
    file.sync_all().map_err(|error| failed_step("sync", path, &error))
}

#[cfg(unix)]
fn create_new_private_file(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PROFILE_FILE_MODE)
        .open(path)
}

#[cfg(not(unix))]
fn create_new_private_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// The rename is durable only once the folder is synced. A platform that can't open a folder (Windows) skips it.
fn sync_folder(folder: &Path) {
    if let Ok(handle) = File::open(folder) {
        let _ = handle.sync_all();
    }
}

fn failed_step(step: &str, path: &Path, error: &std::io::Error) -> String {
    format!("couldn't {step} {}: {error}", path.display())
}

// ---- Reading ----

/// Reads the file once, at start (see the top).
pub fn read_hardware_profile_file(path: &Path) -> ProfileFile {
    let bytes = match read_capped(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return ProfileFile::Missing,
        Err(reason) => return ProfileFile::Ignored(reason),
    };
    let limits = ImportLimits {
        max_file_bytes: HARDWARE_PROFILE_MAX_BYTES,
        ..ImportLimits::default()
    };
    let parsed = match read_json(&bytes, &limits) {
        Ok(parsed) => parsed,
        Err(error) => {
            let reason = format!("{} isn't JSON the node can read ({})", path.display(), error.code());
            return ProfileFile::Ignored(reason);
        }
    };
    match profile_from_value(&parsed.value) {
        Ok((hardware, section)) => ProfileFile::Read(Box::new(ReadProfile { hardware, section })),
        Err(reason) => ProfileFile::Ignored(format!("{}: {reason}", path.display())),
    }
}

/// The file's bytes; None when there is no file. A file over the cap is refused without reading it whole.
fn read_capped(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed_step("open", path, &error)),
    };
    let mut bytes = Vec::new();
    let mut capped = file.take(HARDWARE_PROFILE_MAX_BYTES + 1);
    capped
        .read_to_end(&mut bytes)
        .map_err(|error| failed_step("read", path, &error))?;
    if bytes.len() as u64 > HARDWARE_PROFILE_MAX_BYTES {
        return Err(format!(
            "{} is larger than {HARDWARE_PROFILE_MAX_BYTES} bytes",
            path.display()
        ));
    }
    Ok(Some(bytes))
}

fn profile_from_value(value: &Value) -> Result<(HardwareProfile, SelfTestSection), String> {
    let object = value.as_object().ok_or("it isn't a JSON object")?;
    if object.get("format_version").and_then(Value::as_u64) != Some(FORMAT_VERSION) {
        return Err(format!("its format_version isn't {FORMAT_VERSION}"));
    }
    let hardware_value = object.get("hardware").ok_or("it has no hardware")?;
    let hardware = hardware_profile_from_json(hardware_value)?;
    let section = object
        .get("self_test")
        .and_then(Value::as_object)
        .ok_or("it has no self_test section")?;
    Ok((hardware, section_from_object(section)?))
}

fn section_from_object(object: &Map<String, Value>) -> Result<SelfTestSection, String> {
    let text = |key: &str| -> Result<String, String> {
        match object.get(key) {
            Some(Value::String(value)) => Ok(value.clone()),
            _ => Err(format!("its self_test.{key} isn't text")),
        }
    };
    let indices = object
        .get("gpu_indices")
        .and_then(Value::as_array)
        .ok_or("its self_test.gpu_indices isn't a list")?;
    let mut gpu_indices = Vec::new();
    for index in indices {
        let number = index.as_u64().and_then(|wide| u32::try_from(wide).ok());
        gpu_indices.push(number.ok_or("its self_test.gpu_indices holds something other than GPU indices")?);
    }
    Ok(SelfTestSection {
        job_id: text("job_id")?,
        run_id: text("run_id")?,
        environment_id: text("environment_id")?,
        environment_lock_hash: text("environment_lock_hash")?,
        gpu_indices,
        fingerprint: object.get("fingerprint").cloned().unwrap_or(Value::Null),
    })
}

// ---- The live profile ----

/// The detected profile (with its backend set) as the node starts with it: the pick's `RRS-H4004` verdicts, plus the
/// file's verdicts and time when they are still current. An ignored file that exists is logged with `RRS-S0006`.
pub fn starting_profile(
    detected: HardwareProfile,
    choice: &EnvironmentChoice,
    file: &ProfileFile,
    pick: Option<&CurrentPick>,
) -> HardwareProfile {
    let mut profile = detected;
    profile.self_test_unix_ms = 0;
    profile.self_tests = Vec::new();
    if let ProfileFile::Ignored(reason) = file {
        log_diagnostic(&diagnostic(CODE_UNREADABLE, &[("reason", reason)]), &[]);
    }
    if let ProfileFile::Read(read) = file
        && verdicts_are_current(&read.hardware, &read.section, &profile, pick)
    {
        profile.self_test_unix_ms = read.hardware.self_test_unix_ms;
        merge_verdicts(&mut profile, read.hardware.self_tests.clone());
    }
    let unsupported = pick_verdicts(&profile, choice);
    merge_verdicts(&mut profile, unsupported);
    profile
}

/// True when nothing the verdicts depend on changed since the file was written (see the top).
pub fn verdicts_are_current(
    written: &HardwareProfile,
    section: &SelfTestSection,
    detected: &HardwareProfile,
    pick: Option<&CurrentPick>,
) -> bool {
    let Some(pick) = pick else {
        return false;
    };
    same_gpus(&written.gpus, &detected.gpus)
        && written.driver_version == detected.driver_version
        && written.backend == detected.backend
        && section.environment_id == pick.environment_id
        && section.environment_lock_hash == pick.lock_hash
}

/// The fields a GPU is told apart by; its per-GPU driver text is covered by the profile's `driver_version`.
fn same_gpus(written: &[GpuInfo], detected: &[GpuInfo]) -> bool {
    let key = |gpu: &GpuInfo| {
        (
            gpu.index,
            gpu.name.clone(),
            gpu.architecture.clone(),
            gpu.vram_bytes,
            gpu.vendor.clone(),
        )
    };
    let written_keys: Vec<_> = written.iter().map(key).collect();
    let detected_keys: Vec<_> = detected.iter().map(key).collect();
    written_keys == detected_keys
}

/// One `usable: false` verdict with the pick's `RRS-H4004` for each GPU it can't use. Verdicts are keyed by index
/// alone and indices count per vendor, so a GPU of another vendor whose index the pick tests gets none: the tested
/// GPU's verdict is the one jobs are gated on (the contract question in the M2-20 part C PR).
pub fn pick_verdicts(profile: &HardwareProfile, choice: &EnvironmentChoice) -> Vec<SelfTestVerdict> {
    let tested = self_test_gpu_indices(profile, choice);
    choice
        .unsupported_gpus
        .iter()
        .filter(|gpu| !tested.contains(&gpu.gpu_index))
        .map(|gpu| SelfTestVerdict {
            gpu_index: gpu.gpu_index,
            usable: false,
            diagnostic: Some(diagnostic_to_proto(&gpu.reason)),
        })
        .collect()
}

/// Per GPU: a new verdict replaces the old one; a GPU without one keeps its own. Kept ascending by GPU index, and
/// only for GPUs the profile lists (a verdict for any other GPU is dropped).
pub fn merge_verdicts(profile: &mut HardwareProfile, verdicts: Vec<SelfTestVerdict>) {
    for verdict in verdicts {
        if !profile.gpus.iter().any(|gpu| gpu.index == verdict.gpu_index) {
            continue;
        }
        profile.self_tests.retain(|kept| kept.gpu_index != verdict.gpu_index);
        profile.self_tests.push(verdict);
    }
    profile.self_tests.sort_by_key(|verdict| verdict.gpu_index);
}

/// The GPUs the self-test tests: every detected GPU of the picked environment's vendor that the pick didn't note
/// with `RRS-H4004`, ascending. Empty on a `cpu` pick.
pub fn self_test_gpu_indices(profile: &HardwareProfile, choice: &EnvironmentChoice) -> Vec<u32> {
    let Some(vendor) = environment_vendor(&choice.environment_id) else {
        return Vec::new();
    };
    let is_unsupported = |gpu: &GpuInfo| {
        choice
            .unsupported_gpus
            .iter()
            .any(|unsupported| unsupported.gpu_index == gpu.index && unsupported.vendor == gpu.vendor)
    };
    let mut indices: Vec<u32> = profile
        .gpus
        .iter()
        .filter(|gpu| gpu.vendor == vendor && !is_unsupported(gpu))
        .map(|gpu| gpu.index)
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

/// Why a job may not run on this GPU (`RRS-H1005`'s `{reason}`), or None when its verdict is usable.
pub fn gpu_refusal_reason(profile: &HardwareProfile, gpu_index: u32) -> Option<&'static str> {
    let Some(verdict) = profile.self_tests.iter().find(|verdict| verdict.gpu_index == gpu_index) else {
        return Some(REASON_NOT_TESTED);
    };
    if verdict.usable {
        return None;
    }
    let code = verdict.diagnostic.as_ref().map(|found| found.code.as_str());
    if code == Some(CODE_UNSUPPORTED_GPU) {
        return Some(REASON_UNSUPPORTED);
    }
    Some(REASON_FAILED)
}

/// `node.jsonl` names each unusable GPU with its code, and `RRS-H0001` when the machine has GPUs and none is usable
/// (contracts 4.4, "How the result is used").
pub fn log_unusable_gpus(profile: &HardwareProfile) {
    let mut any_usable = false;
    for verdict in &profile.self_tests {
        if verdict.usable {
            any_usable = true;
            continue;
        }
        if let Some(found) = &verdict.diagnostic {
            log_diagnostic(
                &diagnostic_from_proto(found),
                &[("gpu_index", &verdict.gpu_index.to_string())],
            );
        }
    }
    if !profile.gpus.is_empty() && !any_usable {
        log_diagnostic(&diagnostic(CODE_NO_USABLE_GPU, &[]), &[]);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::environments::pick_environment_id;

    fn gpu(index: u32, vendor: &str, architecture: &str) -> GpuInfo {
        GpuInfo {
            index,
            name: format!("GPU {index}"),
            architecture: architecture.to_string(),
            vram_bytes: 16 << 30,
            vendor: vendor.to_string(),
            driver_version: "595.91.07".to_string(),
        }
    }

    /// The owner's box: NVIDIA 0 (sm_120) and 1 (sm_86), and the AMD iGPU 0 (gfx1036).
    fn owners_box() -> HardwareProfile {
        HardwareProfile {
            gpus: vec![
                gpu(0, "nvidia", "sm_120"),
                gpu(1, "nvidia", "sm_86"),
                gpu(0, "amd", "gfx1036"),
            ],
            driver_version: "595.91.07".to_string(),
            backend: "cuda13".to_string(),
            ..HardwareProfile::default()
        }
    }

    fn passed(gpu_index: u32) -> SelfTestVerdict {
        SelfTestVerdict {
            gpu_index,
            usable: true,
            diagnostic: None,
        }
    }

    fn failed_with(gpu_index: u32, code: &str) -> SelfTestVerdict {
        let found = diagnostic(code, &[("gpu_index", &gpu_index.to_string())]);
        SelfTestVerdict {
            gpu_index,
            usable: false,
            diagnostic: Some(diagnostic_to_proto(&found)),
        }
    }

    fn section(environment_id: &str, lock_hash: &str) -> SelfTestSection {
        SelfTestSection {
            job_id: "job_a".to_string(),
            run_id: "run_a".to_string(),
            environment_id: environment_id.to_string(),
            environment_lock_hash: lock_hash.to_string(),
            gpu_indices: vec![0, 1],
            fingerprint: Value::Null,
        }
    }

    fn pick(environment_id: &str, lock_hash: &str) -> CurrentPick {
        CurrentPick {
            environment_id: environment_id.to_string(),
            lock_hash: lock_hash.to_string(),
        }
    }

    // The NVIDIA GPUs are tested; the iGPU, which shares index 0 with the 5080, gets no RRS-H4004 verdict that would
    // shadow the 5080's (verdicts are keyed by index alone).
    #[test]
    fn the_pick_tests_its_vendors_gpus_and_never_shadows_a_tested_index() {
        let profile = owners_box();
        let choice = pick_environment_id(&profile, &[]);
        assert_eq!(choice.environment_id, "cuda13");
        assert_eq!(self_test_gpu_indices(&profile, &choice), vec![0, 1]);
        assert!(pick_verdicts(&profile, &choice).is_empty());
        let igpu_only = HardwareProfile {
            gpus: vec![gpu(0, "amd", "gfx1036")],
            ..HardwareProfile::default()
        };
        let cpu_choice = pick_environment_id(&igpu_only, &[]);
        assert!(self_test_gpu_indices(&igpu_only, &cpu_choice).is_empty());
        let verdicts = pick_verdicts(&igpu_only, &cpu_choice);
        assert_eq!(verdicts.len(), 1);
        assert_eq!(verdicts[0].diagnostic.as_ref().unwrap().code, CODE_UNSUPPORTED_GPU);
    }

    // Per GPU: a new verdict replaces the old one, a GPU without one keeps its own, and the list stays ascending.
    #[test]
    fn merging_replaces_per_gpu_and_keeps_the_rest() {
        let mut profile = owners_box();
        merge_verdicts(&mut profile, vec![failed_with(1, "RRS-H1002"), passed(0)]);
        merge_verdicts(&mut profile, vec![passed(1)]);
        assert_eq!(profile.self_tests, vec![passed(0), passed(1)]);
        merge_verdicts(&mut profile, vec![failed_with(7, "RRS-H1003")]);
        assert_eq!(
            profile.self_tests.len(),
            2,
            "a GPU the profile doesn't list gets no verdict"
        );
    }

    #[test]
    fn a_job_runs_only_on_a_gpu_with_a_usable_verdict() {
        let mut profile = owners_box();
        assert_eq!(gpu_refusal_reason(&profile, 0), Some(REASON_NOT_TESTED));
        merge_verdicts(
            &mut profile,
            vec![
                passed(0),
                failed_with(1, "RRS-H1001"),
                failed_with(2, CODE_UNSUPPORTED_GPU),
            ],
        );
        profile.gpus.push(gpu(2, "nvidia", "sm_61"));
        merge_verdicts(&mut profile, vec![failed_with(2, CODE_UNSUPPORTED_GPU)]);
        assert_eq!(gpu_refusal_reason(&profile, 0), None);
        assert_eq!(gpu_refusal_reason(&profile, 1), Some(REASON_FAILED));
        assert_eq!(gpu_refusal_reason(&profile, 2), Some(REASON_UNSUPPORTED));
    }

    // Each field the verdicts depend on makes them stale when it changes (contracts 4.4, "Across restarts").
    #[test]
    fn verdicts_are_stale_when_hardware_driver_backend_or_environment_changed() {
        let written = owners_box();
        let section = section("cuda13", "blake3:aa");
        let current = pick("cuda13", "blake3:aa");
        assert!(verdicts_are_current(&written, &section, &owners_box(), Some(&current)));
        let mut other_gpu = owners_box();
        other_gpu.gpus[1].vram_bytes += 1;
        let mut other_driver = owners_box();
        other_driver.driver_version = "600.1".to_string();
        let mut other_backend = owners_box();
        other_backend.backend = "cuda126".to_string();
        let mut other_vendor = owners_box();
        other_vendor.gpus[1].vendor = "amd".to_string();
        let mut other_name = owners_box();
        other_name.gpus[0].name = "another card".to_string();
        let mut other_architecture = owners_box();
        other_architecture.gpus[0].architecture = "sm_89".to_string();
        let changes = [
            other_gpu,
            other_driver,
            other_backend,
            other_vendor,
            other_name,
            other_architecture,
        ];
        for detected in changes {
            assert!(!verdicts_are_current(&written, &section, &detected, Some(&current)));
        }
        let new_lock = pick("cuda13", "blake3:bb");
        assert!(!verdicts_are_current(
            &written,
            &section,
            &owners_box(),
            Some(&new_lock)
        ));
        let named = pick("cuda13", "");
        assert!(!verdicts_are_current(&written, &section, &owners_box(), Some(&named)));
        assert!(!verdicts_are_current(&written, &section, &owners_box(), None));
    }

    fn temporary_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rnhp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    // Written atomically and private, a leftover .tmp replaced, and read back whole; at start the current verdicts
    // and time are kept.
    #[test]
    fn the_file_is_written_privately_and_read_back() {
        let folder = temporary_folder("write");
        let path = folder.join("node/hardware_profile.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(temporary_path(&path), b"leftover").unwrap();
        let mut written = owners_box();
        written.self_test_unix_ms = 1234;
        merge_verdicts(&mut written, vec![passed(0), failed_with(1, "RRS-H1003")]);
        write_hardware_profile_file(&path, &written, &section("cuda13", "blake3:aa")).unwrap();
        assert!(!temporary_path(&path).exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only the user may read it");
        }
        let read = read_hardware_profile_file(&path);
        let ProfileFile::Read(read_back) = &read else {
            panic!("{read:?}");
        };
        assert_eq!(read_back.hardware, written);
        assert_eq!(read_back.section, section("cuda13", "blake3:aa"));
        let choice = pick_environment_id(&owners_box(), &[]);
        let started = starting_profile(owners_box(), &choice, &read, Some(&pick("cuda13", "blake3:aa")));
        assert_eq!(started.self_test_unix_ms, 1234);
        assert_eq!(started.self_tests, written.self_tests);
        let stale = starting_profile(owners_box(), &choice, &read, Some(&pick("cuda13", "blake3:bb")));
        assert_eq!(stale.self_test_unix_ms, 0);
        assert!(stale.self_tests.is_empty());
        fs::remove_dir_all(&folder).unwrap();
    }

    // Missing is no self-test; too large, not JSON, another format_version or a broken section is ignored.
    #[test]
    fn a_file_that_is_not_this_shape_is_ignored() {
        let folder = temporary_folder("read");
        let path = folder.join("hardware_profile.json");
        assert_eq!(read_hardware_profile_file(&path), ProfileFile::Missing);
        let good = profile_file_json(&owners_box(), &section("cuda13", ""));
        let mut other_version = good.clone();
        other_version["format_version"] = Value::from(2);
        let mut broken_section = good.clone();
        broken_section["self_test"]["gpu_indices"] = Value::from("zero");
        let too_large = vec![b' '; usize::try_from(HARDWARE_PROFILE_MAX_BYTES).unwrap() + 1];
        let cases: Vec<Vec<u8>> = vec![
            b"not json".to_vec(),
            serde_json::to_vec(&other_version).unwrap(),
            serde_json::to_vec(&broken_section).unwrap(),
            too_large,
        ];
        for bytes in cases {
            fs::write(&path, &bytes).unwrap();
            assert!(matches!(read_hardware_profile_file(&path), ProfileFile::Ignored(_)));
        }
        fs::write(&path, serde_json::to_vec(&good).unwrap()).unwrap();
        assert!(matches!(read_hardware_profile_file(&path), ProfileFile::Read(_)));
        fs::remove_dir_all(&folder).unwrap();
    }
}
