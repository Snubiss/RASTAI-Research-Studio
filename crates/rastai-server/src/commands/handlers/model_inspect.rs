//! `model.inspect` (contracts 6.6): what one snapshot of the Hugging Face cache holds, read and never written. Only
//! `hf:` refs in M2. The snapshot's `config.json` is read whole within `MAX_CONFIG_BYTES` through the in-house JSON
//! reader; the weights are read through their safetensors headers only, never a tensor byte, within
//! `MAX_INSPECTED_HEADER_BYTES` in all; every file goes through the link rule (rastai-node's hf_cache_reads.rs), and a
//! shard name from the index is checked as a snapshot file name before anything is opened. Names from the cache (a
//! shard's, a tensor's) reach a message only through `shown_name`: one printable line, bounded. The
//! family comes from `fixtures/models/families.json`, embedded at build time, the table the Python registry's test
//! checks too. The fit per GPU is `inspectable_vram_bytes` of rastai-node's models.rs against one `GetHardware` call.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use rastai_core::commands::output::CommandOutput;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::printable::printable_line;
use rastai_formats::byte_source::FileSource;
use rastai_formats::commands::model::{GpuFit, ModelInspectArgs, ModelInspectResult};
use rastai_formats::commands::result_json;
use rastai_formats::json::reader::read_json;
use rastai_formats::limits::ImportLimits;
use rastai_formats::safetensors::header_check::{HEADER_LENGTH_BYTES, read_safetensors_header_length};
use rastai_formats::safetensors::reader::read_safetensors_header;
use rastai_node::hf_cache::repo_dir;
use rastai_node::hf_cache_reads::{
    SCAN_ENTRY_BUDGET, is_commit, is_real_folder, is_repository_id, is_revision, is_snapshot_file_name,
    open_snapshot_file, read_ref_commit,
};
use rastai_node::models::inspectable_vram_bytes;
use rastai_proto::node::v1::GetHardwareResponse;
use rastai_store::index::models::get_model;
use rastai_store::index::reads::open_index_reader;
use serde::Deserialize;
use serde_json::Value;

use crate::commands::context::{CommandContext, store_failure, sync_result};
use crate::commands::handlers::model::daemon_hub_root;
use crate::nodes::node_links::{embedded_node_id, get_hardware_on_node};
use crate::server_state::Server;

/// The family table (contracts 6.6), one file both sides read.
const FAMILY_TABLE_JSON: &str = include_str!("../../../../../fixtures/models/families.json");
/// `config.json`'s bound, the families' `MAX_CONFIG_BYTES` (python rastai_models/loading.py).
pub const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
/// `model.safetensors.index.json`'s bound and the most shards or top-level files read (contracts 6.6).
pub const MAX_WEIGHT_INDEX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_WEIGHT_FILES: usize = 512;
/// The safetensors headers of one model, counted from each file's 8-byte length before its header is read.
pub const MAX_INSPECTED_HEADER_BYTES: u64 = 256 * 1024 * 1024;
/// The longest `model_type` kept.
const MODEL_TYPE_LIMIT_BYTES: usize = 256;
const HF_MODEL_REF_PREFIX: &str = "hf:";
const REVISION_SEPARATOR: char = '@';
const MAIN_BRANCH: &str = "main";
const SNAPSHOTS_FOLDER: &str = "snapshots";
const CONFIG_FILE: &str = "config.json";
const WEIGHT_INDEX_FILE: &str = "model.safetensors.index.json";
const SAFETENSORS_SUFFIX: &str = ".safetensors";
const PICKLE_SUFFIXES: &[&str] = &[".bin", ".pt", ".pth"];
const WEIGHT_MAP_KEY: &str = "weight_map";
const MODEL_TYPE_KEY: &str = "model_type";
const GET_HARDWARE_REQUEST: &str = "GetHardware";
const CODE_INVALID_ARGUMENTS: &str = "RRS-C0002";
const CODE_NOT_IN_CACHE: &str = "RRS-M2001";
const CODE_CONFIG_UNREADABLE: &str = "RRS-M1004";
const CODE_NO_FAMILY: &str = "RRS-M1001";
const CODE_PICKLE_ONLY: &str = "RRS-M2005";
const CODE_INDEX_UNREADABLE: &str = "RRS-M2006";
const CODE_INDEX_MISMATCH: &str = "RRS-M2007";
const CODE_TENSOR_IN_TWO_FILES: &str = "RRS-M2008";
const CODE_HEADERS_TOO_LARGE: &str = "RRS-M2009";
const CODE_NODE_DIDNT_ANSWER: &str = "RRS-N2010";
const EXPECTED_HF_REF: &str = "hf:<repository id> or hf:<repository id>@<revision>";

#[derive(Deserialize)]
struct FamilyTable {
    families: Vec<FamilyRow>,
}

#[derive(Deserialize)]
struct FamilyRow {
    name: String,
    model_types: Vec<String>,
}

/// The snapshot one `hf:` ref names: the repository, the commit and the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedSnapshot {
    pub repository: String,
    pub commit: String,
    pub repository_dir: PathBuf,
    pub folder: PathBuf,
}

/// What a model's weights hold: the tensors' data bytes in all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeightSummary {
    pub size_bytes: u64,
}

/// `model.inspect` (see the top). Nothing is written and nothing is fetched.
pub(crate) async fn inspect(
    context: &CommandContext<'_>,
    arguments: ModelInspectArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let (repository, revision) = parse_hf_ref(&arguments.model_ref)?;
    let hub_root = daemon_hub_root(server);
    let model_ref = arguments.model_ref.clone();
    let read = tokio::task::spawn_blocking(move || read_snapshot(&hub_root, &repository, &revision, &model_ref)).await;
    let (snapshot, config, weights) = match read {
        Ok(found) => found?,
        Err(_) => return Err(vec![not_in_cache(&arguments.model_ref)]),
    };
    let resolved_ref = format!(
        "{HF_MODEL_REF_PREFIX}{}{REVISION_SEPARATOR}{}",
        snapshot.repository, snapshot.commit
    );
    let model_type = model_type_of(&config);
    let family = family_of(&model_type);
    let mut warnings = Vec::new();
    if family.is_empty() {
        warnings.push(diagnostic(CODE_NO_FAMILY, &[("model_name", &resolved_ref)]));
    }
    let mut result = ModelInspectResult {
        model_ref: resolved_ref.clone(),
        family,
        model_type,
        size_bytes: weights.size_bytes,
        config,
        ..ModelInspectResult::default()
    };
    add_index_row(server, &mut result)?;
    if let Some(hardware) = hardware_of_embedded_node(server, &mut warnings).await {
        result.fits = gpu_fits(&hardware, weights.size_bytes);
    }
    let mut output = sync_result(result_json(&result));
    output.warnings = warnings;
    Ok(output)
}

/// An `hf:` ref as its repository and revision (`main` without one). Another kind of ref, or one past the bounds of
/// 6.6, is `RRS-C0002`.
pub fn parse_hf_ref(model_ref: &str) -> Result<(String, String), Vec<Diagnostic>> {
    let invalid = || {
        vec![diagnostic(
            CODE_INVALID_ARGUMENTS,
            &[("found", model_ref), ("expected", EXPECTED_HF_REF)],
        )]
    };
    let rest = model_ref.strip_prefix(HF_MODEL_REF_PREFIX).ok_or_else(invalid)?;
    let (repository, revision) = match rest.split_once(REVISION_SEPARATOR) {
        Some((repository, revision)) => (repository, revision),
        None => (rest, MAIN_BRANCH),
    };
    if !is_repository_id(repository) || !is_revision(revision) {
        return Err(invalid());
    }
    Ok((repository.to_string(), revision.to_string()))
}

fn not_in_cache(model_ref: &str) -> Diagnostic {
    diagnostic(CODE_NOT_IN_CACHE, &[("model_name", model_ref)])
}

/// The snapshot, its config and its weights, read from the cache (blocking).
fn read_snapshot(
    hub_root: &Path,
    repository: &str,
    revision: &str,
    model_ref: &str,
) -> Result<(InspectedSnapshot, Value, WeightSummary), Vec<Diagnostic>> {
    let snapshot = find_snapshot(hub_root, repository, revision).ok_or_else(|| vec![not_in_cache(model_ref)])?;
    let config = read_config(&snapshot)?;
    let weights = read_weights(&snapshot, model_ref)?;
    Ok((snapshot, config, weights))
}

/// A commit names `snapshots/<commit>/`; another revision is read from `refs/<revision>`. None when the cache lacks
/// the repository, the ref or the snapshot.
/// The repository folder, `snapshots` and the commit folder must be real folders: a linked one is not in the cache.
pub fn find_snapshot(hub_root: &Path, repository: &str, revision: &str) -> Option<InspectedSnapshot> {
    let repository_dir = repo_dir(hub_root, repository);
    let snapshots_dir = repository_dir.join(SNAPSHOTS_FOLDER);
    if !is_real_folder(&repository_dir) || !is_real_folder(&snapshots_dir) {
        return None;
    }
    let commit = if is_commit(revision) {
        revision.to_string()
    } else {
        read_ref_commit(&repository_dir, revision)?
    };
    let folder = snapshots_dir.join(&commit);
    is_real_folder(&folder).then(|| InspectedSnapshot {
        repository: repository.to_string(),
        commit,
        repository_dir,
        folder,
    })
}

/// Reads at most `limit` bytes of a snapshot file by the link rule; None when the rule refuses it or it is missing,
/// `Err(length)` when it is longer than `limit`.
fn read_snapshot_file(snapshot: &InspectedSnapshot, name: &str, limit: u64) -> Option<Result<Vec<u8>, u64>> {
    let file = open_snapshot_file(&snapshot.repository_dir, &snapshot.folder, name).ok()?;
    let length = file.metadata().ok()?.len();
    if length > limit {
        return Some(Err(length));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return Some(Err(bytes.len() as u64));
    }
    Some(Ok(bytes))
}

/// `config.json`, whole: missing, too large, not JSON or not an object is `RRS-M1004`.
fn read_config(snapshot: &InspectedSnapshot) -> Result<Value, Vec<Diagnostic>> {
    let unreadable = |reason: &str| {
        vec![diagnostic(
            CODE_CONFIG_UNREADABLE,
            &[("file_name", CONFIG_FILE), ("reason", reason)],
        )]
    };
    let bytes = match read_snapshot_file(snapshot, CONFIG_FILE, MAX_CONFIG_BYTES) {
        None => return Err(unreadable("it is missing or not a file of the cache")),
        Some(Err(_)) => return Err(unreadable("it is larger than 4 MiB")),
        Some(Ok(bytes)) => bytes,
    };
    let value = parse_json(&bytes, MAX_CONFIG_BYTES).map_err(|reason| unreadable(&reason))?;
    if !value.is_object() {
        return Err(unreadable("it isn't a JSON object"));
    }
    Ok(value)
}

fn parse_json(bytes: &[u8], limit: u64) -> Result<Value, String> {
    let limits = ImportLimits {
        max_file_bytes: limit,
        ..ImportLimits::default()
    };
    read_json(bytes, &limits)
        .map(|parsed| parsed.value)
        .map_err(|error| format!("it isn't JSON the reader takes ({})", error.code()))
}

/// `config.json`'s `model_type` string; empty when it has none, it isn't a string or it is past 256 bytes.
pub fn model_type_of(config: &Value) -> String {
    match config.get(MODEL_TYPE_KEY) {
        Some(Value::String(model_type)) if model_type.len() <= MODEL_TYPE_LIMIT_BYTES => model_type.clone(),
        _ => String::new(),
    }
}

/// The in-house family whose `model_types` hold `model_type`, from the family table; empty when none does.
pub fn family_of(model_type: &str) -> String {
    let Ok(table) = serde_json::from_str::<FamilyTable>(FAMILY_TABLE_JSON) else {
        return String::new();
    };
    if model_type.is_empty() {
        return String::new();
    }
    table
        .families
        .into_iter()
        .find(|family| family.model_types.iter().any(|known| known == model_type))
        .map(|family| family.name)
        .unwrap_or_default()
}

// ---- The weights ----

/// The weights by their headers (contracts 6.6): the shards of `model.safetensors.index.json` when there is one, else
/// every top-level `*.safetensors` file.
fn read_weights(snapshot: &InspectedSnapshot, model_ref: &str) -> Result<WeightSummary, Vec<Diagnostic>> {
    let mut budget = HeaderBudget {
        spent: 0,
        model_ref: model_ref.to_string(),
    };
    if let Some(index) = read_snapshot_file(snapshot, WEIGHT_INDEX_FILE, MAX_WEIGHT_INDEX_BYTES) {
        let bytes = index.map_err(|_| vec![index_unreadable("it is larger than 64 MiB")])?;
        return read_indexed_weights(snapshot, &bytes, &mut budget);
    }
    read_top_level_weights(snapshot, &mut budget)
}

fn index_unreadable(reason: &str) -> Diagnostic {
    diagnostic(
        CODE_INDEX_UNREADABLE,
        &[("file_name", WEIGHT_INDEX_FILE), ("reason", reason)],
    )
}

fn index_mismatch(reason: &str) -> Diagnostic {
    diagnostic(
        CODE_INDEX_MISMATCH,
        &[("file_name", WEIGHT_INDEX_FILE), ("reason", reason)],
    )
}

/// The shards an index names, each holding its tensors; a tensor in two shards, a shard missing or lacking a tensor
/// the index gives it is `RRS-M2007`.
fn read_indexed_weights(
    snapshot: &InspectedSnapshot,
    index_bytes: &[u8],
    budget: &mut HeaderBudget,
) -> Result<WeightSummary, Vec<Diagnostic>> {
    let index = parse_json(index_bytes, MAX_WEIGHT_INDEX_BYTES).map_err(|reason| vec![index_unreadable(&reason)])?;
    let Some(Value::Object(weight_map)) = index.get(WEIGHT_MAP_KEY) else {
        return Err(vec![index_unreadable("it has no weight_map object")]);
    };
    let mut tensors_of_shard: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (tensor, shard) in weight_map {
        let Value::String(shard) = shard else {
            return Err(vec![index_unreadable("a weight_map value isn't a file name")]);
        };
        // Before any open: an absolute name, `..`, or a name past the bound would leave the snapshot.
        if !is_snapshot_file_name(shard) {
            let reason = format!("the shard name {} isn't a file of the snapshot", shown_name(shard));
            return Err(vec![index_unreadable(&reason)]);
        }
        tensors_of_shard
            .entry(shard.clone())
            .or_default()
            .insert(tensor.clone());
    }
    if tensors_of_shard.len() > MAX_WEIGHT_FILES {
        return Err(vec![index_unreadable("it names more than 512 shards")]);
    }
    let mut size_bytes: u64 = 0;
    let mut owner_of_tensor: BTreeMap<String, String> = BTreeMap::new();
    for (shard, wanted) in &tensors_of_shard {
        let Some(header) = read_header(snapshot, shard, budget)? else {
            let reason = format!("the shard {} is missing or not a file of the cache", shown_name(shard));
            return Err(vec![index_mismatch(&reason)]);
        };
        for entry in &header {
            if let Some(other) = owner_of_tensor.insert(entry.0.clone(), shard.clone()) {
                let reason = format!(
                    "{} is in {} and {}",
                    shown_name(&entry.0),
                    shown_name(&other),
                    shown_name(shard)
                );
                return Err(vec![index_mismatch(&reason)]);
            }
            size_bytes = size_bytes.saturating_add(entry.1);
        }
        let held: BTreeSet<&str> = header.iter().map(|entry| entry.0.as_str()).collect();
        if let Some(lacking) = wanted.iter().find(|tensor| !held.contains(tensor.as_str())) {
            let reason = format!("{} doesn't hold {}", shown_name(shard), shown_name(lacking));
            return Err(vec![index_mismatch(&reason)]);
        }
    }
    Ok(WeightSummary { size_bytes })
}

/// Every `*.safetensors` file at the snapshot's top level, at most 512; a tensor in two of them is `RRS-M2008`. None
/// at all is `RRS-M2005` beside pickle weights and `RRS-M2001` otherwise.
fn read_top_level_weights(
    snapshot: &InspectedSnapshot,
    budget: &mut HeaderBudget,
) -> Result<WeightSummary, Vec<Diagnostic>> {
    let found = top_level_weight_files(&snapshot.folder, MAX_WEIGHT_FILES, SCAN_ENTRY_BUDGET);
    if found.too_many {
        let reason = "the snapshot holds more than 512 safetensors files, or too many entries to look through";
        return Err(vec![diagnostic(
            CODE_INDEX_UNREADABLE,
            &[("file_name", "the snapshot"), ("reason", reason)],
        )]);
    }
    let mut files = found.safetensors;
    files.sort();
    if files.is_empty() {
        let code = if found.has_pickles {
            CODE_PICKLE_ONLY
        } else {
            CODE_NOT_IN_CACHE
        };
        return Err(vec![diagnostic(code, &[("model_name", &budget.model_ref)])]);
    }
    let mut size_bytes: u64 = 0;
    let mut owner_of_tensor: BTreeMap<String, String> = BTreeMap::new();
    for name in &files {
        let Some(header) = read_header(snapshot, name, budget)? else {
            continue;
        };
        for (tensor, bytes) in header {
            if let Some(other) = owner_of_tensor.insert(tensor.clone(), name.clone()) {
                return Err(vec![diagnostic(
                    CODE_TENSOR_IN_TWO_FILES,
                    &[
                        ("tensor_name", &shown_name(&tensor)),
                        ("file_name", &shown_name(&other)),
                        ("other_file_name", &shown_name(name)),
                    ],
                )]);
            }
            size_bytes = size_bytes.saturating_add(bytes);
        }
    }
    Ok(WeightSummary { size_bytes })
}

/// The top-level weight files of a snapshot folder: every `*.safetensors` name, whatever the directory order, and
/// whether a pickle file is beside them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TopLevelWeights {
    pub safetensors: Vec<String>,
    pub has_pickles: bool,
    /// More than `max_files` safetensors files, or more than `max_entries` entries: `RRS-M2006`.
    pub too_many: bool,
}

/// Every entry is looked at (up to `max_entries`) and the safetensors names are kept before any cut, so which files
/// are seen never depends on the order `readdir` gives.
pub fn top_level_weight_files(folder: &Path, max_files: usize, max_entries: u64) -> TopLevelWeights {
    let mut found = TopLevelWeights::default();
    let Ok(entries) = fs::read_dir(folder) else {
        return found;
    };
    let mut entries_read: u64 = 0;
    for entry in entries.filter_map(Result::ok) {
        entries_read += 1;
        if entries_read > max_entries {
            found.too_many = true;
            return found;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(SAFETENSORS_SUFFIX) {
            found.safetensors.push(name);
        } else if PICKLE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix)) {
            found.has_pickles = true;
        }
        if found.safetensors.len() > max_files {
            found.too_many = true;
            return found;
        }
    }
    found
}

/// A name read from the cache (a shard's, a tensor's) as it may appear in a message: one printable line without
/// control, escape or bidirectional characters, at most `MESSAGE_MAX_CHARACTERS` characters (rastai-diag printable.rs).
pub fn shown_name(name: &str) -> String {
    printable_line(name.as_bytes())
}

/// The header bytes read so far for one model, against `MAX_INSPECTED_HEADER_BYTES`.
struct HeaderBudget {
    spent: u64,
    model_ref: String,
}

/// One file's tensors with their data bytes, by its header only. None when the link rule refuses the file or it is
/// missing. The header's length counts against the budget before the header is read (`RRS-M2009`); a damaged header
/// keeps the reader's `RRS-E60xx` code.
fn read_header(
    snapshot: &InspectedSnapshot,
    name: &str,
    budget: &mut HeaderBudget,
) -> Result<Option<Vec<(String, u64)>>, Vec<Diagnostic>> {
    let Ok(file) = open_snapshot_file(&snapshot.repository_dir, &snapshot.folder, name) else {
        return Ok(None);
    };
    let header_length = header_length_of(&file)?;
    budget.spent = budget.spent.saturating_add(header_length);
    if budget.spent > MAX_INSPECTED_HEADER_BYTES {
        let spent = budget.spent.to_string();
        let limit = MAX_INSPECTED_HEADER_BYTES.to_string();
        return Err(vec![diagnostic(
            CODE_HEADERS_TOO_LARGE,
            &[
                ("model_name", &budget.model_ref),
                ("header_bytes", &spent),
                ("limit_bytes", &limit),
            ],
        )]);
    }
    let header = read_safetensors_header(&FileSource { file }).map_err(|problem| vec![problem])?;
    let tensors = header
        .entries
        .into_iter()
        .map(|entry| (entry.name, entry.end.saturating_sub(entry.start)))
        .collect();
    Ok(Some(tensors))
}

/// The header length from the file's first 8 bytes, checked as the reader checks it.
fn header_length_of(file: &File) -> Result<u64, Vec<Diagnostic>> {
    let file_length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let mut prefix = Vec::new();
    let reader = file;
    let _ = reader.take(HEADER_LENGTH_BYTES).read_to_end(&mut prefix);
    read_safetensors_header_length(&prefix, file_length).map_err(|problem| vec![problem])
}

// ---- The index row and the fit ----

fn add_index_row(server: &Server, result: &mut ModelInspectResult) -> Result<(), Vec<Diagnostic>> {
    let reader = open_index_reader(&server.store.index_readers).map_err(|error| store_failure(&error))?;
    if let Some(row) = get_model(&reader, &result.model_ref).map_err(|error| store_failure(&error))? {
        result.license = row.license;
        result.gated = row.gated;
        result.model_hash = row.model_hash;
    }
    Ok(())
}

/// One `GetHardware` call on the embedded node; its failure is no answer and the warning `RRS-N2010`, with the
/// call's code as the reason.
async fn hardware_of_embedded_node(server: &Server, warnings: &mut Vec<Diagnostic>) -> Option<GetHardwareResponse> {
    let node_id = embedded_node_id(server);
    match get_hardware_on_node(server, &node_id).await {
        Ok(hardware) => Some(hardware),
        Err(failure) => {
            let reason = format!("{}: {}", failure.code, failure.message);
            warnings.push(diagnostic(
                CODE_NODE_DIDNT_ANSWER,
                &[
                    ("node_id", &node_id),
                    ("request", GET_HARDWARE_REQUEST),
                    ("reason", &reason),
                ],
            ));
            None
        }
    }
}

/// One fit per GPU of the profile: `inspectable_vram_bytes`, against the telemetry's free VRAM of that GPU.
pub fn gpu_fits(hardware: &GetHardwareResponse, size_bytes: u64) -> Vec<GpuFit> {
    let needed = inspectable_vram_bytes(size_bytes);
    let gpus = hardware
        .hardware
        .as_ref()
        .map(|profile| profile.gpus.clone())
        .unwrap_or_default();
    let telemetry = hardware
        .telemetry
        .as_ref()
        .map(|now| now.gpus.clone())
        .unwrap_or_default();
    gpus.iter()
        .map(|gpu| {
            let free = telemetry
                .iter()
                .find(|sample| sample.gpu_index == gpu.index)
                .map_or(0, |sample| {
                    sample.vram_total_bytes.saturating_sub(sample.vram_used_bytes)
                });
            GpuFit {
                gpu_index: gpu.index,
                vram_bytes_needed: needed,
                fits: free >= needed,
            }
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rastai_proto::common::v1::{GpuInfo, GpuTelemetry, HardwareProfile, NodeTelemetry};

    #[test]
    fn hf_refs_are_bounded_and_default_to_main() {
        assert_eq!(
            parse_hf_ref("hf:acme/tiny").unwrap(),
            ("acme/tiny".to_string(), "main".to_string())
        );
        assert_eq!(parse_hf_ref("hf:gpt2@refs/pr/1").unwrap().1, "refs/pr/1");
        for bad in ["acme/tiny", "ckpt:abc", "hf:../x", "hf:a/b@", "hf:a/b@a b", "hf:a--b"] {
            assert_eq!(parse_hf_ref(bad).unwrap_err()[0].code, "RRS-C0002", "{bad}");
        }
    }

    // The cap on top-level safetensors files: at the cap every name is kept, one past it is too many (`RRS-M2006`
    // for the caller), whatever else sits beside them.
    #[test]
    fn more_top_level_safetensors_files_than_the_cap_are_too_many() {
        let folder = std::env::temp_dir().join(format!("rsv-{}-weight-cap", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("config.json"), b"{}").unwrap();
        fs::write(folder.join("a.safetensors"), b"").unwrap();
        fs::write(folder.join("b.safetensors"), b"").unwrap();
        let at_cap = top_level_weight_files(&folder, 2, 100);
        assert!(!at_cap.too_many);
        assert_eq!(at_cap.safetensors.len(), 2);
        fs::write(folder.join("c.safetensors"), b"").unwrap();
        assert!(top_level_weight_files(&folder, 2, 100).too_many);
        let _ = fs::remove_dir_all(&folder);
    }

    // The family table is the one file; the model types of M2's two families find them, and nothing else does.
    #[test]
    fn the_family_comes_from_the_table() {
        assert_eq!(family_of("gemma3_text"), "gemma3");
        assert_eq!(family_of("gemma3"), "gemma3");
        assert_eq!(family_of("llama"), "llama");
        assert_eq!(family_of("mistral"), "");
        assert_eq!(family_of(""), "");
        assert_eq!(model_type_of(&serde_json::json!({"model_type": "llama"})), "llama");
        assert_eq!(model_type_of(&serde_json::json!({"model_type": 3})), "");
        assert_eq!(model_type_of(&serde_json::json!({"model_type": "x".repeat(257)})), "");
    }

    // The fit: the weights plus 15 percent against each GPU's free VRAM.
    #[test]
    fn each_gpu_gets_a_fit_from_its_free_vram() {
        let hardware = GetHardwareResponse {
            hardware: Some(HardwareProfile {
                gpus: vec![
                    GpuInfo {
                        index: 0,
                        ..GpuInfo::default()
                    },
                    GpuInfo {
                        index: 1,
                        ..GpuInfo::default()
                    },
                ],
                ..HardwareProfile::default()
            }),
            telemetry: Some(NodeTelemetry {
                gpus: vec![
                    GpuTelemetry {
                        gpu_index: 0,
                        vram_total_bytes: 1000,
                        vram_used_bytes: 885,
                        ..GpuTelemetry::default()
                    },
                    GpuTelemetry {
                        gpu_index: 1,
                        vram_total_bytes: 1000,
                        vram_used_bytes: 886,
                        ..GpuTelemetry::default()
                    },
                ],
                ..NodeTelemetry::default()
            }),
            ..GetHardwareResponse::default()
        };
        let fits = gpu_fits(&hardware, 100);
        assert_eq!(fits.len(), 2);
        assert_eq!(fits[0].vram_bytes_needed, 115);
        assert!(fits[0].fits);
        assert!(!fits[1].fits);
    }
}
