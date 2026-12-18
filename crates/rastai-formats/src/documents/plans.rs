//! The dry-run plans of the install and download commands (contracts 6.5): what a command would do, with the disk
//! check it runs first. A dry run returns only the plan; a real run starts the job and returns the same plan.
//!
//! A plan is a command's result type, so its description carries the schema id of the command it belongs to
//! (`rastai.command.model.download/1`), like the rest of the command's types.

use serde::{Deserialize, Serialize};

use crate::commands::command_type;
use crate::describe::types::{FieldDescription, FieldKind, REQUIRED, TypeDescription, field, list_of};

const MODEL_DOWNLOAD_COMMAND_ID: &str = "model.download";
const ENVIRONMENT_INSTALL_COMMAND_ID: &str = "system.env.install";
const MODEL_DOWNLOAD_PLAN_FILE_TYPE: &str = "ModelDownloadPlanFile";

/// What `model.download` would fetch, from the Hub's answer for one commit, and whether the disk holds it (contracts
/// 6.5). The license fields are the repository's own text: untrusted, bounded and shown as text, never as markup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDownloadPlan {
    /// The repository, a Hugging Face repository id.
    pub model_ref: String,
    /// The commit the plan resolved the requested revision to; the job downloads exactly this commit.
    pub revision: String,
    /// The files the download fetches, in the order it fetches them, with their sizes.
    pub files: Vec<ModelDownloadPlanFile>,
    pub headers_only: bool,
    /// The bytes the files take in total.
    pub size_bytes: u64,
    /// The bytes still to fetch: the total less what the cache already holds, whole or partial.
    pub download_bytes: u64,
    /// The free space on the Hugging Face cache's disk before the download starts.
    pub free_bytes: u64,
    /// True when `download_bytes` plus `storage.free_space_margin_bytes` fit in `free_bytes`; a real run that doesn't
    /// fit is refused with RRS-S3001 before any job starts.
    pub enough_space: bool,
    /// The license id the model card names (several joined with ", "); empty when it names none.
    pub license: String,
    /// The page with the license's text (the card's `license_link`, a relative one resolved on huggingface.co at the
    /// plan's commit), or the model's own page for a gated repository; empty when there is none. Any https host is
    /// kept, so clients open it only through `ui/open-link`, which asks first.
    pub license_url: String,
    /// True when the Hub says the repository is gated: a real run goes on only when `hf.license.check` answers
    /// `accepted: true`.
    pub gated: bool,
}

/// One file of a download's plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDownloadPlanFile {
    /// The file's name in the repository.
    pub name: String,
    /// Its size as the Hub lists it.
    pub size_bytes: u64,
}

/// What `system.env.install` would create or sync for one backend.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentInstallPlan {
    pub environment_id: String,
    pub backend: String,
    /// `blake3:<64 hex>` of the lockfile the sync uses (ADR-0009 decision 8).
    pub lock_hash: String,
    /// The bytes the backend's packages need, PyTorch included: the node's expected download.
    pub size_bytes: u64,
    /// The free space under the node's data directory before the sync starts (RRS-S3001 when it is short).
    pub free_bytes: u64,
    /// True when the environment is already ready with this lock: a real run only checks it again.
    pub ready: bool,
    /// True when `size_bytes` plus `storage.free_space_margin_bytes` fit in `free_bytes`.
    pub enough_space: bool,
}

pub fn describe_model_download_plan() -> TypeDescription {
    let mut fields = download_plan_files_fields();
    fields.extend(download_plan_disk_and_license_fields());
    command_type(
        "ModelDownloadPlan",
        MODEL_DOWNLOAD_COMMAND_ID,
        "What a model download would fetch, with its license and the disk check.",
        fields,
    )
}

/// What the download fetches and how much of it is still to come.
fn download_plan_files_fields() -> Vec<FieldDescription> {
    vec![
        field(
            "model_ref",
            FieldKind::String,
            REQUIRED,
            "The repository that would be downloaded, a Hugging Face repository id.",
        ),
        field(
            "revision",
            FieldKind::String,
            REQUIRED,
            "The commit the requested revision resolved to; the job downloads exactly this commit.",
        ),
        field(
            "files",
            list_of(FieldKind::Type(MODEL_DOWNLOAD_PLAN_FILE_TYPE.to_string())),
            REQUIRED,
            "The files the download fetches, in order, with their sizes.",
        ),
        field(
            "headers_only",
            FieldKind::Boolean,
            REQUIRED,
            "True when only the safetensors headers would be fetched.",
        ),
        field(
            "size_bytes",
            FieldKind::Integer,
            REQUIRED,
            "The bytes the files take in total.",
        ),
        field(
            "download_bytes",
            FieldKind::Integer,
            REQUIRED,
            "The bytes still to fetch: the total less what the cache already holds.",
        ),
    ]
}

/// The disk check and the repository's license and gated flag.
fn download_plan_disk_and_license_fields() -> Vec<FieldDescription> {
    vec![
        field(
            "free_bytes",
            FieldKind::Integer,
            REQUIRED,
            "The free space on the cache's disk before the download starts.",
        ),
        field(
            "enough_space",
            FieldKind::Boolean,
            REQUIRED,
            "True when the bytes to fetch and the free-space margin fit on the disk; a real run that doesn't fit is refused with RRS-S3001.",
        ),
        field(
            "license",
            FieldKind::String,
            REQUIRED,
            "The license id the model card names; empty when it names none. The repository's own text, shown as text.",
        ),
        field(
            "license_url",
            FieldKind::String,
            REQUIRED,
            "The page with the license's text (a relative license_link resolved on huggingface.co at the plan's commit), or the model's page for a gated repository; empty when there is none. Any https host is kept, so clients open it only after asking (ui/open-link).",
        ),
        field(
            "gated",
            FieldKind::Boolean,
            REQUIRED,
            "True when the repository is gated: a real run needs hf.license.check to answer accepted first.",
        ),
    ]
}

pub fn describe_model_download_plan_file() -> TypeDescription {
    let fields = vec![
        field(
            "name",
            FieldKind::String,
            REQUIRED,
            "The file's name in the repository.",
        ),
        field(
            "size_bytes",
            FieldKind::Integer,
            REQUIRED,
            "The file's size as the Hub lists it.",
        ),
    ];
    command_type(
        MODEL_DOWNLOAD_PLAN_FILE_TYPE,
        MODEL_DOWNLOAD_COMMAND_ID,
        "One file of a download's plan.",
        fields,
    )
}

pub fn describe_environment_install_plan() -> TypeDescription {
    let fields = vec![
        field(
            "environment_id",
            FieldKind::String,
            REQUIRED,
            "The environment that would be synced.",
        ),
        field("backend", FieldKind::String, REQUIRED, "The backend it is for."),
        field(
            "lock_hash",
            FieldKind::String,
            REQUIRED,
            "The hash of the lockfile the sync uses, as blake3:<64 hex>.",
        ),
        field(
            "size_bytes",
            FieldKind::Integer,
            REQUIRED,
            "The bytes the backend's packages need, PyTorch included: the node's expected download.",
        ),
        field(
            "free_bytes",
            FieldKind::Integer,
            REQUIRED,
            "The free space under the data directory before the sync starts.",
        ),
        field(
            "ready",
            FieldKind::Boolean,
            REQUIRED,
            "True when the environment is already ready with this lock; a real run only checks it again.",
        ),
        field(
            "enough_space",
            FieldKind::Boolean,
            REQUIRED,
            "True when the expected download and the free-space margin fit on the disk.",
        ),
    ];
    command_type(
        "EnvironmentInstallPlan",
        ENVIRONMENT_INSTALL_COMMAND_ID,
        "What an environment install would create or sync, with the disk check.",
        fields,
    )
}
