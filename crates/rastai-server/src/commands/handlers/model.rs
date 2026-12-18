//! `model.list` and `model.download` (contracts 6.6; flows/platform.md 1.3–1.5); `model.inspect` is model_inspect.rs.
//!
//! - **`model.list`** scans the Hugging Face cache on each call (`scan_cache`, bounded and by the link rule of
//!   rastai-node's hf_cache_reads.rs) and joins each snapshot with its `models` row. Nothing is written.
//! - **`model.download`** runs the steps of 6.6 in order: the arguments, offline mode, the optional token, the one
//!   Hub request of the plan (rastai-node's `read_download_listing`), the plan (a dry run stops here), the disk, the
//!   license of a gated repository, then the submit: the live job of the same download when there is one, else a new
//!   run with its `job_spec.json` and `queued` row (scheduler/downloads.rs). The match and the submit happen under
//!   `Scheduler.launch_lock`, the lock the resubmission pass takes, so two requests never make two jobs.
//! - **The token** is read only for the plan's request and the license check, held for those requests and sent to
//!   the Hub only; it is in no result, diagnostic or log line.

use std::path::{Path, PathBuf};

use rastai_core::commands::output::CommandOutput;
use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::settings::{NodeSettings, node_settings};
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_warn;
use rastai_formats::commands::model::{
    ModelDownloadArgs, ModelDownloadFile, ModelDownloadResult, ModelListArgs, ModelListResult, ModelSummary,
};
use rastai_formats::commands::result_json;
use rastai_formats::documents::plans::{ModelDownloadPlan, ModelDownloadPlanFile};
use rastai_node::downloads::{RepoFile, RepoListing, bytes_still_needed, offline_from_environment};
use rastai_node::error::NodeError;
use rastai_node::hf_account::{license_url_of, read_download_listing};
use rastai_node::hf_cache::{is_safe_relative_name, repo_dir};
use rastai_node::hf_cache_reads::{CacheScan, is_repository_id, is_revision, scan_cache};
use rastai_node::jobs::download_job::hub_cache_root;
use rastai_proto::node::v1::{JobKind, JobSpec};
use rastai_store::disk_space::free_bytes;
use rastai_store::error::{StoreError, store_error_diagnostic};
use rastai_store::index::models::get_model;
use rastai_store::index::reads::open_index_reader;

use crate::commands::context::{CommandContext, core_failure, store_failure, sync_result};
use crate::commands::handlers::system::{
    LicenseFailure, check_license_with_hub, forward_egress_reports, hub_endpoint, hub_failure, missing_token_failure,
    server_failure,
};
use crate::nodes::node_links::embedded_node_id;
use crate::scheduler::downloads::{
    DownloadIdentity, PlannedDownload, download_identity, live_matching_download, submit_download,
};
use crate::secrets::{HF_TOKEN_ACCOUNT, get_optional_secret};
use crate::server_state::Server;

/// The most rows `model.list` answers (contracts 6.6).
pub const MAX_LISTED_MODELS: usize = 10_000;
/// A file name of a plan or of `files[]` (contracts 6.6).
pub const FILE_NAME_LIMIT_BYTES: usize = 1024;
const HF_CACHE_SOURCE: &str = "hf_cache";
const HF_MODEL_REF_PREFIX: &str = "hf:";
const LICENSE_CHECK_COMMAND_ID: &str = "hf.license.check";
const CODE_INVALID_ARGUMENTS: &str = "RRS-C0002";
const CODE_LIST_CUT: &str = "RRS-C0011";
const CODE_LACKS_CAPABILITY: &str = "RRS-N0004";
const CODE_KEPT_TOKEN_FILE_FAILURES: &[&str] = &["RRS-S4005", "RRS-S4006"];
const EXPECTED_REPOSITORY: &str = "a Hugging Face repository id: one or two parts of 1 to 96 characters from A-Z, a-z, 0-9, \
                                   '.', '_' and '-', not starting with '.' or '-', without '..' or '--'";
const EXPECTED_REVISION: &str =
    "a branch, tag or commit of 1 to 255 printable characters without a space, '\\', '?', '#' or '%'";
const EXPECTED_FILE_NAME: &str = "a relative file name of at most 1024 bytes, without '..'";
const EXPECTED_DISTINCT_FILE_NAMES: &str = "each file name once";
const EXPECTED_NO_COMMIT: &str = "no commit: the daemon sets it in the job's spec";
const EXPECTED_HASH_WITH_URL: &str = "a hash for a file with a url";
const URL_FILES_CAPABILITY: &str = "files with a url";
const HEADERS_ONLY_CAPABILITY: &str = "headers_only downloads";

// ---- model.list ----

/// The snapshots in the Hugging Face cache, joined with the `models` index (see the top).
pub(crate) async fn list(
    context: &CommandContext<'_>,
    _arguments: ModelListArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let root = daemon_hub_root(server);
    let scan = tokio::task::spawn_blocking(move || scan_cache(&root))
        .await
        .unwrap_or_default();
    log_skipped_entries(&scan);
    let (snapshots, cut_warning) = listed_snapshots(&scan, MAX_LISTED_MODELS);
    let models = listed_models(server, snapshots)?;
    let mut output = sync_result(result_json(&ModelListResult { models }));
    output.warnings.extend(cut_warning);
    Ok(output)
}

/// One snapshot as `model.list` lists it: its `model_ref` and the bytes it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSnapshot {
    pub model_ref: String,
    pub size_bytes: u64,
}

/// The scan's snapshots by `model_ref` in byte order, at most `limit`, cut before the index is asked about any; and
/// `RRS-C0011` naming `limit` when that cut, or a bound of the scan, left something out.
pub fn listed_snapshots(scan: &CacheScan, limit: usize) -> (Vec<ListedSnapshot>, Option<Diagnostic>) {
    let mut snapshots: Vec<ListedSnapshot> = scan
        .snapshots
        .iter()
        .map(|snapshot| ListedSnapshot {
            model_ref: format!("{HF_MODEL_REF_PREFIX}{}@{}", snapshot.repository, snapshot.commit),
            size_bytes: snapshot.size_bytes,
        })
        .collect();
    snapshots.sort_by(|first, second| first.model_ref.as_bytes().cmp(second.model_ref.as_bytes()));
    let cut = snapshots.len() > limit;
    snapshots.truncate(limit);
    let warning = (cut || scan.cut).then(|| diagnostic(CODE_LIST_CUT, &[("limit", &limit.to_string())]));
    (snapshots, warning)
}

/// Each listed snapshot joined with its `models` row, in the order given.
fn listed_models(server: &Server, snapshots: Vec<ListedSnapshot>) -> Result<Vec<ModelSummary>, Vec<Diagnostic>> {
    let reader = open_index_reader(&server.store.index_readers).map_err(|error| store_failure(&error))?;
    let mut models = Vec::new();
    for snapshot in snapshots {
        let model_ref = snapshot.model_ref;
        let indexed = get_model(&reader, &model_ref).map_err(|error| store_failure(&error))?;
        let mut summary = ModelSummary {
            model_ref,
            source: HF_CACHE_SOURCE.to_string(),
            size_bytes: snapshot.size_bytes,
            ..ModelSummary::default()
        };
        if let Some(row) = indexed {
            summary.license = row.license;
            summary.model_hash = row.model_hash;
            summary.gated = row.gated;
        }
        models.push(summary);
    }
    Ok(models)
}

fn log_skipped_entries(scan: &CacheScan) {
    for skipped in &scan.skipped {
        log_warn("a Hugging Face cache entry was skipped", &[("entry", skipped)]);
    }
    if scan.skipped_count > scan.skipped.len() as u64 {
        let count = scan.skipped_count.to_string();
        log_warn("more Hugging Face cache entries were skipped", &[("count", &count)]);
    }
}

/// The node's settings as the daemon resolves them now: the same rules the node's downloads read.
pub(crate) fn daemon_node_settings(server: &Server) -> NodeSettings {
    let settings = server
        .settings
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    node_settings(&settings)
}

/// The Hugging Face cache: `hf.cache_dir`, else `hf_cache_dir` (contracts 8.1), as the embedded node writes it.
pub(crate) fn daemon_hub_root(server: &Server) -> PathBuf {
    hub_cache_root(&daemon_node_settings(server))
}

// ---- model.download ----

/// The steps of contracts 6.6 `model.download` (see the top).
pub(crate) async fn download(
    context: &CommandContext<'_>,
    arguments: ModelDownloadArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    check_download_arguments(&arguments)?;
    let settings = daemon_node_settings(server);
    if offline_from_environment(settings.hf_offline) {
        return Err(hub_failure(&NodeError::ModelOffline {
            repository: arguments.model_ref.clone(),
        }));
    }
    let token = optional_hub_token(server)?;
    let listing = read_listing(context, &arguments, &token).await?;
    let root = hub_cache_root(&settings);
    let (plan, files) = download_plan(&arguments, &listing, &root, settings.free_space_margin_bytes)?;
    if context.dry_run {
        return Ok(sync_result(result_json(&ModelDownloadResult { plan })));
    }
    if !plan.enough_space {
        return Err(not_enough_space(&root, &plan, settings.free_space_margin_bytes));
    }
    if plan.gated {
        check_license(context, &arguments.model_ref, &plan).await?;
    }
    let job_id = submit_or_match(server, &arguments, &plan, &files).await?;
    Ok(CommandOutput {
        result_json: result_json(&ModelDownloadResult { plan }),
        job_id,
        ..CommandOutput::default()
    })
}

/// Step 1: the bounds of 6.6 before any request or file access (`RRS-C0002`), then the parts the node can't fetch
/// yet (`RRS-N0004`).
pub fn check_download_arguments(arguments: &ModelDownloadArgs) -> Result<(), Vec<Diagnostic>> {
    let invalid = |found: &str, expected: &str| {
        vec![diagnostic(
            CODE_INVALID_ARGUMENTS,
            &[("found", found), ("expected", expected)],
        )]
    };
    if !is_repository_id(&arguments.model_ref) {
        return Err(invalid(&arguments.model_ref, EXPECTED_REPOSITORY));
    }
    if !arguments.revision.is_empty() && !is_revision(&arguments.revision) {
        return Err(invalid(&arguments.revision, EXPECTED_REVISION));
    }
    if !arguments.commit.is_empty() {
        return Err(invalid(&arguments.commit, EXPECTED_NO_COMMIT));
    }
    let mut seen_names = std::collections::BTreeSet::new();
    for file in &arguments.files {
        if file.name.len() > FILE_NAME_LIMIT_BYTES || !is_safe_relative_name(&file.name) {
            return Err(invalid(&file.name, EXPECTED_FILE_NAME));
        }
        // A name twice would be counted and fetched twice; the caller's list is refused rather than changed.
        if !seen_names.insert(file.name.as_str()) {
            return Err(invalid(&file.name, EXPECTED_DISTINCT_FILE_NAMES));
        }
        if !file.url.is_empty() && file.hash.is_empty() {
            return Err(invalid(&file.name, EXPECTED_HASH_WITH_URL));
        }
    }
    let lacks = |capability: &str| {
        vec![diagnostic(
            CODE_LACKS_CAPABILITY,
            &[("node_id", ""), ("capability", capability)],
        )]
    };
    if arguments.files.iter().any(|file| !file.url.is_empty()) {
        return Err(lacks(URL_FILES_CAPABILITY));
    }
    if arguments.headers_only {
        return Err(lacks(HEADERS_ONLY_CAPABILITY));
    }
    Ok(())
}

/// Step 3: `hf_token` as an optional caller (8.5). The value, when there is one, and the code of a file that is
/// `RRS-S4005` or `RRS-S4006`, kept for step 4. A store that can't answer is no token.
struct HubToken {
    value: Option<String>,
    kept_failure: Option<Diagnostic>,
}

fn optional_hub_token(server: &Server) -> Result<HubToken, Vec<Diagnostic>> {
    let found = get_optional_secret(&server.secrets, &server.paths, HF_TOKEN_ACCOUNT)
        .map_err(|error| server_failure(&error))?;
    let kept_failure = found
        .warning
        .filter(|warning| CODE_KEPT_TOKEN_FILE_FAILURES.contains(&warning.code.as_str()));
    Ok(HubToken {
        value: found.value,
        kept_failure,
    })
}

/// Step 4: the one Hub request, under `hf_api`. A kept token-file failure replaces a 401 or a 404.
async fn read_listing(
    context: &CommandContext<'_>,
    arguments: &ModelDownloadArgs,
    token: &HubToken,
) -> Result<RepoListing, Vec<Diagnostic>> {
    let server = context.server;
    let (endpoint, reports) = hub_endpoint(server, &context.journal_id);
    let repository = arguments.model_ref.clone();
    let revision = arguments.revision.clone();
    let value = token.value.clone();
    let request = async move { read_download_listing(&endpoint, value.as_deref(), &repository, &revision).await };
    let (answer, ()) = tokio::join!(request, forward_egress_reports(server, reports));
    answer.map_err(|error| {
        let token_may_matter = matches!(error, NodeError::HfTokenRejected | NodeError::ModelNotFound { .. });
        match (&token.kept_failure, token_may_matter) {
            (Some(kept), true) => vec![kept.clone()],
            _ => hub_failure(&error),
        }
    })
}

/// Step 5: the plan, and the files it picked from the listing. A requested name the listing lacks is `RRS-N3004`.
pub fn download_plan(
    arguments: &ModelDownloadArgs,
    listing: &RepoListing,
    hub_root: &Path,
    margin_bytes: u64,
) -> Result<(ModelDownloadPlan, Vec<RepoFile>), Vec<Diagnostic>> {
    let files = picked_files(arguments, listing)?;
    let size_bytes = files.iter().fold(0_u64, |total, file| total.saturating_add(file.size));
    let repository_dir = repo_dir(hub_root, &arguments.model_ref);
    let download_bytes = bytes_still_needed(&repository_dir, &files).unwrap_or(size_bytes);
    let free = free_bytes(&nearest_existing_folder(hub_root)).unwrap_or(0);
    let plan = ModelDownloadPlan {
        model_ref: arguments.model_ref.clone(),
        revision: listing.commit.clone(),
        files: files
            .iter()
            .map(|file| ModelDownloadPlanFile {
                name: file.name.clone(),
                size_bytes: file.size,
            })
            .collect(),
        headers_only: arguments.headers_only,
        size_bytes,
        download_bytes,
        free_bytes: free,
        enough_space: download_bytes.saturating_add(margin_bytes) <= free,
        license: listing.license.clone(),
        license_url: license_url_of(
            &listing.license_link,
            &arguments.model_ref,
            &listing.commit,
            listing.gated,
        ),
        gated: listing.gated,
    };
    Ok((plan, files))
}

/// The repository's files, or the requested names in the order given.
fn picked_files(arguments: &ModelDownloadArgs, listing: &RepoListing) -> Result<Vec<RepoFile>, Vec<Diagnostic>> {
    if arguments.files.is_empty() {
        return Ok(listing.files.clone());
    }
    let mut picked = Vec::new();
    for wanted in &arguments.files {
        let Some(file) = listing.files.iter().find(|file| file.name == wanted.name) else {
            return Err(hub_failure(&NodeError::ModelNotFound {
                repository: arguments.model_ref.clone(),
                file_name: wanted.name.clone(),
            }));
        };
        picked.push(file.clone());
    }
    Ok(picked)
}

/// The cache folder, or its nearest parent that exists: the volume a download would write to.
fn nearest_existing_folder(folder: &Path) -> PathBuf {
    let mut candidate = folder.to_path_buf();
    while !candidate.exists() {
        if !candidate.pop() {
            return PathBuf::from(".");
        }
    }
    candidate
}

/// Step 6: `RRS-S3001` with the needed and free bytes.
fn not_enough_space(hub_root: &Path, plan: &ModelDownloadPlan, margin_bytes: u64) -> Vec<Diagnostic> {
    let error = StoreError::NotEnoughFreeSpace {
        path: hub_root.to_path_buf(),
        needed_bytes: plan.download_bytes,
        margin_bytes,
        free_bytes: plan.free_bytes,
    };
    vec![store_error_diagnostic(&error)]
}

/// Step 7: a gated repository goes on only when `hf.license.check`'s check answers `accepted: true`. No token is
/// `RRS-N3007` (or the lookup's own code); `accepted: false` is `RRS-N3005` with the fix `hf.license.check`.
async fn check_license(
    context: &CommandContext<'_>,
    repository: &str,
    plan: &ModelDownloadPlan,
) -> Result<(), Vec<Diagnostic>> {
    let server = context.server;
    let found = get_optional_secret(&server.secrets, &server.paths, HF_TOKEN_ACCOUNT)
        .map_err(|error| server_failure(&error))?;
    if let Some(file_failure) = found.warning
        && found.value.is_none()
    {
        return Err(vec![file_failure]);
    }
    let Some(token) = found.value else {
        return Err(missing_token_failure(server));
    };
    let (endpoint, reports) = hub_endpoint(server, &context.journal_id);
    let repo_id = repository.to_string();
    let check = async move { check_license_with_hub(&endpoint, Some(&token), &repo_id).await };
    let (answer, ()) = tokio::join!(check, forward_egress_reports(server, reports));
    match answer {
        Ok(result) if result.accepted => Ok(()),
        Ok(_) => Err(license_not_accepted(repository, &plan.license_url)),
        Err(LicenseFailure::NoToken) => Err(missing_token_failure(server)),
        Err(LicenseFailure::Refused(failure)) => Err(failure),
    }
}

fn license_not_accepted(repository: &str, license_url: &str) -> Vec<Diagnostic> {
    let mut failure = rastai_node::error::node_error_diagnostic(&NodeError::ModelGated {
        repository: repository.to_string(),
    });
    failure.fix_command_id = LICENSE_CHECK_COMMAND_ID.to_string();
    failure.fix_arguments_json = serde_json::json!({ "repo_id": repository }).to_string();
    if !license_url.is_empty() {
        failure.fix_text = license_url.to_string();
    }
    vec![failure]
}

/// Step 8: the live job of the same download on the embedded node, else a new run and its `queued` job. Both under
/// `Scheduler.launch_lock` (see the top).
async fn submit_or_match(
    server: &Server,
    arguments: &ModelDownloadArgs,
    plan: &ModelDownloadPlan,
    files: &[RepoFile],
) -> Result<String, Vec<Diagnostic>> {
    let node_id = embedded_node_id(server);
    let spec = download_job_spec(arguments, plan, files)?;
    let identity: DownloadIdentity = download_identity(&spec).ok_or_else(|| {
        vec![diagnostic(
            CODE_INVALID_ARGUMENTS,
            &[("found", &arguments.model_ref), ("expected", EXPECTED_REPOSITORY)],
        )]
    })?;
    let _launching = server.scheduler.launch_lock.lock().await;
    if let Some(job_id) = live_matching_download(server, &node_id, &identity, "")? {
        return Ok(job_id);
    }
    let planned = PlannedDownload {
        size_bytes: plan.size_bytes,
        download_bytes: plan.download_bytes,
    };
    submit_download(server, spec, &node_id, planned).await
}

/// The job's spec: a new run, the plan's commit and the plan's file names (so the job fetches exactly what was
/// planned, and the match compares the same set).
fn download_job_spec(
    arguments: &ModelDownloadArgs,
    plan: &ModelDownloadPlan,
    files: &[RepoFile],
) -> Result<JobSpec, Vec<Diagnostic>> {
    let run_id = new_id(IdPrefix::Run).map_err(|error| core_failure(&error))?;
    let job_arguments = ModelDownloadArgs {
        model_ref: arguments.model_ref.clone(),
        revision: arguments.revision.clone(),
        files: files
            .iter()
            .map(|file| ModelDownloadFile {
                name: file.name.clone(),
                ..ModelDownloadFile::default()
            })
            .collect(),
        headers_only: plan.headers_only,
        commit: plan.revision.clone(),
    };
    Ok(JobSpec {
        run_id,
        kind: JobKind::Download as i32,
        arguments_json: result_json(&job_arguments),
        ..JobSpec::default()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn args(model_ref: &str) -> ModelDownloadArgs {
        ModelDownloadArgs {
            model_ref: model_ref.to_string(),
            ..ModelDownloadArgs::default()
        }
    }

    fn codes(result: Result<(), Vec<Diagnostic>>) -> String {
        result.unwrap_err()[0].code.clone()
    }

    // Contracts 6.6 step 1: every bound is RRS-C0002 before any request; url files and headers_only are RRS-N0004.
    #[test]
    fn download_arguments_are_bounded_before_any_request() {
        assert!(check_download_arguments(&args("google/gemma-3-1b-it")).is_ok());
        for bad in ["../x", "a/b/c", "a--b", ""] {
            assert_eq!(codes(check_download_arguments(&args(bad))), "RRS-C0002", "{bad}");
        }
        let revision = ModelDownloadArgs {
            revision: "a b".to_string(),
            ..args("gpt2")
        };
        assert_eq!(codes(check_download_arguments(&revision)), "RRS-C0002");
        let commit = ModelDownloadArgs {
            commit: COMMIT.to_string(),
            ..args("gpt2")
        };
        assert_eq!(codes(check_download_arguments(&commit)), "RRS-C0002");
        let file = |name: &str, url: &str, hash: &str| ModelDownloadArgs {
            files: vec![ModelDownloadFile {
                name: name.to_string(),
                url: url.to_string(),
                hash: hash.to_string(),
            }],
            ..args("gpt2")
        };
        assert_eq!(codes(check_download_arguments(&file("../x", "", ""))), "RRS-C0002");
        assert_eq!(
            codes(check_download_arguments(&file(&"x".repeat(1025), "", ""))),
            "RRS-C0002"
        );
        assert_eq!(
            codes(check_download_arguments(&file("a", "https://x", ""))),
            "RRS-C0002"
        );
        assert_eq!(
            codes(check_download_arguments(&file("a", "https://x", "blake3:00"))),
            "RRS-N0004"
        );
        // A name twice is refused, not deduplicated: the caller's list stays the plan's order.
        let twice = ModelDownloadArgs {
            files: vec![
                ModelDownloadFile {
                    name: "a".to_string(),
                    ..ModelDownloadFile::default()
                },
                ModelDownloadFile {
                    name: "a".to_string(),
                    ..ModelDownloadFile::default()
                },
            ],
            ..args("gpt2")
        };
        assert_eq!(codes(check_download_arguments(&twice)), "RRS-C0002");
        let headers = ModelDownloadArgs {
            headers_only: true,
            ..args("gpt2")
        };
        assert_eq!(codes(check_download_arguments(&headers)), "RRS-N0004");
    }

    fn listing() -> RepoListing {
        let file = |name: &str, size: u64| RepoFile {
            name: name.to_string(),
            blob_name: format!("blob{size}"),
            sha256: String::new(),
            size,
        };
        RepoListing {
            commit: COMMIT.to_string(),
            files: vec![file("config.json", 10), file("model.safetensors", 90)],
            license: "mit".to_string(),
            license_link: String::new(),
            gated: false,
        }
    }

    // Step 5: the requested names in their order, a name the listing lacks is RRS-N3004, the cache counts.
    #[test]
    fn the_plan_picks_files_and_counts_what_the_cache_holds() {
        let root = std::env::temp_dir().join(format!("rsv-plan-{}", std::process::id()));
        let repository = repo_dir(&root, "acme/tiny");
        std::fs::create_dir_all(repository.join("blobs")).unwrap();
        std::fs::write(repository.join("blobs/blob10"), b"0123456789").unwrap();
        std::fs::write(repository.join("blobs/blob90.incomplete"), vec![0_u8; 30]).unwrap();
        let whole = download_plan(&args("acme/tiny"), &listing(), &root, 0).unwrap().0;
        assert_eq!((whole.size_bytes, whole.download_bytes), (100, 60));
        assert_eq!(whole.revision, COMMIT);
        assert!(whole.enough_space);
        let picked = ModelDownloadArgs {
            files: vec![
                ModelDownloadFile {
                    name: "model.safetensors".to_string(),
                    ..ModelDownloadFile::default()
                },
                ModelDownloadFile {
                    name: "config.json".to_string(),
                    ..ModelDownloadFile::default()
                },
            ],
            ..args("acme/tiny")
        };
        let plan = download_plan(&picked, &listing(), &root, 0).unwrap().0;
        let names: Vec<&str> = plan.files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["model.safetensors", "config.json"]);
        let missing = ModelDownloadArgs {
            files: vec![ModelDownloadFile {
                name: "nope.bin".to_string(),
                ..ModelDownloadFile::default()
            }],
            ..args("acme/tiny")
        };
        assert_eq!(
            download_plan(&missing, &listing(), &root, 0).unwrap_err()[0].code,
            "RRS-N3004"
        );
        assert!(
            !download_plan(&args("acme/tiny"), &listing(), &root, u64::MAX)
                .unwrap()
                .0
                .enough_space
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // model.list's cut: sorted by model_ref in byte order before the cut, RRS-C0011 naming the limit when the cut or
    // the scan's own bounds left something out, and no warning otherwise.
    #[test]
    fn the_list_is_sorted_then_cut_with_its_warning() {
        let snapshot = |repository: &str| rastai_node::hf_cache_reads::SnapshotSummary {
            repository: repository.to_string(),
            commit: COMMIT.to_string(),
            size_bytes: 1,
        };
        let scan = CacheScan {
            snapshots: vec![snapshot("acme/c"), snapshot("acme/a"), snapshot("acme/B")],
            ..CacheScan::default()
        };
        let (listed, warning) = listed_snapshots(&scan, 2);
        let refs: Vec<&str> = listed.iter().map(|row| row.model_ref.as_str()).collect();
        assert_eq!(refs, [format!("hf:acme/B@{COMMIT}"), format!("hf:acme/a@{COMMIT}")]);
        let warning = warning.unwrap();
        assert_eq!(warning.code, "RRS-C0011");
        assert!(warning.message.contains('2'), "{}", warning.message);
        let (listed, warning) = listed_snapshots(&scan, 3);
        assert_eq!(listed.len(), 3);
        assert!(warning.is_none());
        let scan_cut = CacheScan { cut: true, ..scan };
        assert_eq!(listed_snapshots(&scan_cut, 3).1.unwrap().code, "RRS-C0011");
    }
}
