//! The `system` commands built so far (contracts 6.4): `system.status`, `system.shutdown` and `system.bundle` (6.7, its
//! work in support_bundle.rs), and with them (layout 8.1) `secret.*` and `hf.*`. The others (`system.doctor`,
//! `system.hardware`, `system.env.*`, updates, crash reports) answer their area's "not available yet" code from
//! dispatch.rs until their milestones.
//!
//! `secret.*` goes through secrets.rs, which keeps the stores' order (contracts 8.5). `hf.login` asks the Hub whose
//! account the token is before it stores it, and `hf.license.check` reads the token back and asks the Hub
//! (platform flow 1.4). Both Hub calls go through rastai-node's `hf_account.rs` with an egress tag, and each report
//! the tag sends becomes an ephemeral `egress.active` event on the bus while the call runs. No value reaches a
//! result, a diagnostic or the log: the journal redacts the `secret` fields (commands/journal.rs).

use std::path::Path;

use rastai_core::commands::output::CommandOutput;
use rastai_core::paths::read_path_environment;
use rastai_core::states::parse_job_state;
use rastai_core::time::now_unix_ms;
use rastai_core::versions::{
    API_PACKAGES, APP_VERSION, NODE_PROTOCOL_VERSION, PLUGIN_API_VERSION, WORKER_PROTOCOL_VERSION,
};
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_formats::commands::hf::{HfLicenseCheckArgs, HfLicenseCheckResult, HfLoginArgs, HfLoginResult};
use rastai_formats::commands::result_json;
use rastai_formats::commands::secret::{
    SecretDeleteArgs, SecretDeleteResult, SecretListArgs, SecretListResult, SecretSetArgs, SecretSetResult,
};
use rastai_formats::commands::settings::SettingsGetArgs;
use rastai_formats::commands::system::{
    SystemBundleArgs, SystemBundleResult, SystemShutdownArgs, SystemShutdownResult, SystemStatusArgs,
    SystemStatusResult,
};
use rastai_formats::error::FormatsError;
use rastai_node::error::{NodeError, node_error_diagnostic};
use rastai_node::hf_account::{
    HF_API_EGRESS_PURPOSE, HubEndpoint, hf_whoami, license_page_link, probe_license_access, read_hub_license,
};
use rastai_proto::common::v1::{EventClass, JobState};
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{BusEvent, EgressActive, EventPayload};
use rastai_store::index::runs::JobFilter;
use rastai_transport::http_client::{EgressReport, EgressTag};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

use crate::commands::context::{CommandContext, sync_result};
use crate::commands::handlers::job::read_jobs;
use crate::commands::handlers::node::node_summaries;
use crate::commands::handlers::settings;
use crate::error::{ServerError, server_error_diagnostic};
use crate::events::bus::publish;
use crate::events::daemon_events::DAEMON_SOURCE;
use crate::nodes::node_links::{embedded_node_id, get_hardware_on_node};
use crate::secrets::{
    HF_TOKEN_ACCOUNT, delete_secret, get_optional_secret, get_secret, list_secrets, preview_delete_secret, set_secret,
};
use crate::server_state::Server;
use crate::shutdown::request_shutdown;
use crate::support_bundle::{
    BUNDLE_FAILED_JOBS, BundleInputs, BundleLimits, build_bundle, bundle_failed_jobs, check_bundle_path,
    write_bundle_file,
};

/// The job states of a job whose process runs on (contracts 9.1), which a daemon stop leaves running.
const RUNNING_JOB_STATES: &[JobState] = &[
    JobState::Starting,
    JobState::Running,
    JobState::Paused,
    JobState::Stopping,
    JobState::Lost,
];

/// The fix a missing or rejected Hugging Face token points at (platform flow 1.4: "RRS-N3007 with fix hf.login").
const HF_LOGIN_COMMAND_ID: &str = "hf.login";
const EGRESS_ACTIVE_EVENT: &str = "egress.active";
/// Reports a Hub call's tag can hold before the bus takes them; the transport drops any past it (its section 4.6).
const EGRESS_REPORT_BUFFER: usize = 16;
/// The longest Hugging Face token `hf.login` accepts. Real tokens are under 100 characters.
const HF_TOKEN_LIMIT_BYTES: usize = 1024;
const HF_TOKEN_EXPECTED: &str = "a token of 1 to 1024 visible ASCII characters with no spaces";
/// The support bundle's failed-jobs list reads only this state (contracts 6.7).
const FAILED_JOB_STATE: &str = "failed";
const CODE_ZIP_UNWRITABLE: &str = "RRS-E1008";
const ZIP_FAILED_REASON: &str = "the support bundle's zip couldn't be built";
const CODE_BUNDLE_WRITE_FAILED: &str = "RRS-S3005";
const BUNDLE_TASK_FAILED_REASON: &str = "the support bundle's work stopped before it finished";

/// The daemon's versions and its nodes, the embedded one first.
pub(crate) async fn status(
    context: &CommandContext<'_>,
    _arguments: SystemStatusArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let result = SystemStatusResult {
        app_version: APP_VERSION.to_string(),
        plugin_api_version: PLUGIN_API_VERSION.to_string(),
        node_protocol_version: NODE_PROTOCOL_VERSION,
        worker_protocol_version: WORKER_PROTOCOL_VERSION,
        api_packages: API_PACKAGES.iter().map(|package| package.to_string()).collect(),
        nodes: node_summaries(context.server)?,
    };
    Ok(sync_result(result_json(&result)))
}

/// Asks the daemon to stop, the same way SIGTERM does (shutdown.rs). The answer still goes out: the listeners finish
/// the requests they hold. Jobs keep running in their own process groups, and the answer names the ones that run
/// on: every job that has started and not ended. A dry run stops nothing.
pub(crate) async fn shutdown(
    context: &CommandContext<'_>,
    _arguments: SystemShutdownArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let running_job_ids = read_jobs(context.server, &JobFilter::default())?
        .into_iter()
        .filter(|job| parse_job_state(&job.state).is_some_and(|state| RUNNING_JOB_STATES.contains(&state)))
        .map(|job| job.job_id)
        .collect();
    if !context.dry_run {
        request_shutdown(context.server);
    }
    let result = SystemShutdownResult { running_job_ids };
    Ok(sync_result(result_json(&result)))
}

/// Stores a secret under its name: the keychain when it answers, else `secrets.enc` with one `RRS-S4001`.
/// A dry run stores nothing.
pub(crate) async fn secret_set(
    context: &CommandContext<'_>,
    arguments: SecretSetArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let mut output = sync_result(result_json(&SecretSetResult {
        name: arguments.name.clone(),
    }));
    if !context.dry_run {
        let server = context.server;
        let written = set_secret(&server.secrets, &server.paths, &arguments.name, &arguments.value)
            .map_err(|error| server_failure(&error))?;
        output.warnings.extend(written.warning);
    }
    Ok(output)
}

/// Removes a secret from both stores. A dry run says whether a store holds it and removes nothing.
pub(crate) async fn secret_delete(
    context: &CommandContext<'_>,
    arguments: SecretDeleteArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    // A dry run answers what the delete would do, with the same refusals and the same RRS-S4008, and removes nothing.
    let deleted = if context.dry_run {
        preview_delete_secret(&server.secrets, &server.paths, &arguments.name)
    } else {
        delete_secret(&server.secrets, &server.paths, &arguments.name)
    }
    .map_err(|error| server_failure(&error))?;
    let mut output = sync_result(result_json(&SecretDeleteResult {
        name: arguments.name,
        removed: deleted.removed,
    }));
    output.warnings.extend(deleted.warning);
    Ok(output)
}

/// Every secret's name and store, never a value.
pub(crate) async fn secret_list(
    context: &CommandContext<'_>,
    _arguments: SecretListArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let listing = list_secrets(&server.secrets, &server.paths).map_err(|error| server_failure(&error))?;
    let mut output = sync_result(result_json(&SecretListResult {
        secrets: listing.secrets,
    }));
    output.warnings.extend(listing.warning);
    Ok(output)
}

/// Asks the Hub whose account the token is, then stores it as `hf_token`. A token the Hub refuses is never stored.
/// A dry run asks the Hub and stores nothing.
pub(crate) async fn hf_login(
    context: &CommandContext<'_>,
    arguments: HfLoginArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let token = clean_hf_token(&arguments.token).map_err(|error| server_failure(&error))?;
    let (endpoint, reports) = hub_endpoint(server, &context.journal_id);
    let whoami = async move { hf_whoami(&endpoint, &token).await.map(|username| (username, token)) };
    let (answer, ()) = tokio::join!(whoami, forward_egress_reports(server, reports));
    let (username, token) = answer.map_err(|error| hub_failure(&error))?;
    let mut output = sync_result(result_json(&HfLoginResult { username }));
    if !context.dry_run {
        let written = set_secret(&server.secrets, &server.paths, HF_TOKEN_ACCOUNT, &token)
            .map_err(|error| server_failure(&error))?;
        output.warnings.extend(written.warning);
    }
    Ok(output)
}

/// A pasted token without the spaces or newline around it, refused before any request when it still isn't one: an
/// empty one, a long one, or one with a space, a control character or non-ASCII text inside would make an invalid
/// Authorization header, which the Hub call would report as a Hub out of reach (`RRS-N3014`). The refusal is
/// `RRS-C0002` and describes the token by kind only.
fn clean_hf_token(token: &str) -> Result<String, ServerError> {
    let trimmed = token.trim();
    let found = if trimmed.is_empty() {
        "an empty token".to_string()
    } else if trimmed.len() > HF_TOKEN_LIMIT_BYTES {
        format!("a token of {} bytes", trimmed.len())
    } else if !trimmed.bytes().all(|byte| byte.is_ascii_graphic()) {
        "a token with a space, a control character or non-ASCII text inside".to_string()
    } else {
        return Ok(trimmed.to_string());
    };
    Err(ServerError::SecretArgumentInvalid {
        found,
        expected: HF_TOKEN_EXPECTED,
    })
}

/// Whether the signed-in account may download a gated model: the metadata says if it is gated and which license it
/// names, then a HEAD on one file it lists asks the Hub. Only a gated repository needs the token (contracts 8.5), so
/// a keychain that isn't answering never fails an ungated one. No token for a gated one is `RRS-N3007` with the fix
/// `hf.login` (or `RRS-S4004` when a keychain that isn't answering may hold it). A license not accepted yet is an
/// answer, not a failure: `accepted: false` with the page to accept it on, and no diagnostic.
pub(crate) async fn hf_license_check(
    context: &CommandContext<'_>,
    arguments: HfLicenseCheckArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    // Contracts 8.5: the check needs the token for a gated repository only. A refused or damaged file fails it with
    // that code either way; a keychain that isn't answering is no token here, and a gated repository then gets
    // RRS-S4004 from `missing_token_failure`.
    let found = get_optional_secret(&server.secrets, &server.paths, HF_TOKEN_ACCOUNT)
        .map_err(|error| server_failure(&error))?;
    if let Some(file_failure) = found.warning {
        return Err(vec![file_failure]);
    }
    let token = found.value;
    let (endpoint, reports) = hub_endpoint(server, &context.journal_id);
    let repo_id = arguments.repo_id;
    let check = async move { check_license_with_hub(&endpoint, token.as_deref(), &repo_id).await };
    let (answer, ()) = tokio::join!(check, forward_egress_reports(server, reports));
    match answer {
        Ok(result) => Ok(license_answer(result)),
        Err(LicenseFailure::NoToken) => Err(missing_token_failure(server)),
        Err(LicenseFailure::Refused(failure)) => Err(failure),
    }
}

/// The check's result. One not accepted is the answer `accepted: false` with the page to accept it on, and nothing
/// else: `RRS-N3005` is an error, and a download gets it on a 403 (flow 1.5), never a successful check (flow 1.4).
fn license_answer(result: HfLicenseCheckResult) -> CommandOutput {
    sync_result(result_json(&result))
}

/// Why a license check stopped: no token for a gated model, or a diagnostic.
pub(crate) enum LicenseFailure {
    NoToken,
    Refused(Vec<Diagnostic>),
}

impl From<Vec<Diagnostic>> for LicenseFailure {
    fn from(failure: Vec<Diagnostic>) -> LicenseFailure {
        LicenseFailure::Refused(failure)
    }
}

/// A gated model needs the token. When the lookup that needs it fails (`RRS-S4002`, `RRS-S4004`), that is the
/// answer; when no store holds it, `RRS-N3007` with the fix `hf.login`.
pub(crate) fn missing_token_failure(server: &Server) -> Vec<Diagnostic> {
    match get_secret(&server.secrets, &server.paths, HF_TOKEN_ACCOUNT) {
        Err(error) => server_failure(&error),
        Ok(_) => hub_failure(&NodeError::HfTokenRejected),
    }
}

pub(crate) async fn check_license_with_hub(
    endpoint: &HubEndpoint,
    token: Option<&str>,
    repo_id: &str,
) -> Result<HfLicenseCheckResult, LicenseFailure> {
    let license = read_hub_license(endpoint, token, repo_id)
        .await
        .map_err(|error| hub_failure(&error))?;
    let license_url = if license.gated {
        license_page_link(&license, repo_id)
    } else {
        license.license_link.clone()
    };
    let mut result = HfLicenseCheckResult {
        repo_id: repo_id.to_string(),
        accepted: true,
        license: license.license.clone(),
        license_url,
    };
    if !license.gated {
        return Ok(result);
    }
    let Some(token) = token else {
        return Err(LicenseFailure::NoToken);
    };
    result.accepted = probe_license_access(endpoint, token, repo_id, &license.probe_file)
        .await
        .map_err(|error| hub_failure(&error))?;
    Ok(result)
}

/// The Hub as `hf.*` reaches it, with an egress tag whose reports `forward_egress_reports` takes, under the purpose of
/// the daemon's own Hub API requests.
pub(crate) fn hub_endpoint(server: &Server, subject_id: &str) -> (HubEndpoint, mpsc::Receiver<EgressReport>) {
    let (reports, receiver) = mpsc::channel(EGRESS_REPORT_BUFFER);
    let hub = server
        .hf_hub
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let tag = EgressTag {
        purpose: HF_API_EGRESS_PURPOSE.to_string(),
        subject_id: subject_id.to_string(),
        reports,
    };
    let endpoint = HubEndpoint { hub, egress: Some(tag) };
    (endpoint, receiver)
}

/// Publishes each report as `egress.active` until the call holding the tag ends and drops it.
pub(crate) async fn forward_egress_reports(server: &Server, mut reports: mpsc::Receiver<EgressReport>) {
    while let Some(report) = reports.recv().await {
        publish(&server.bus, egress_event(report));
    }
}

/// The ephemeral event the egress badge reads (contracts 7.3).
fn egress_event(report: EgressReport) -> BusEvent {
    let subject_id = report.subject_id.clone();
    let active = EgressActive {
        purpose: report.purpose,
        host: report.host,
        subject_id: report.subject_id,
    };
    BusEvent {
        bus_sequence: 0,
        event_type: EGRESS_ACTIVE_EVENT.to_string(),
        event_class: EventClass::Ephemeral as i32,
        subject_id,
        source: DAEMON_SOURCE.to_string(),
        emitted_unix_ms: now_unix_ms(),
        payload: Some(EventPayload {
            payload: Some(Payload::EgressActive(active)),
        }),
    }
}

pub(crate) fn server_failure(error: &ServerError) -> Vec<Diagnostic> {
    vec![server_error_diagnostic(error)]
}

/// A Hub failure as the command's diagnostic. A missing or rejected token points at `hf.login`; a license not
/// accepted yet points at `hf.license.check` again, as its catalog entry says.
pub(crate) fn hub_failure(error: &NodeError) -> Vec<Diagnostic> {
    let mut failure = node_error_diagnostic(error);
    if matches!(error, NodeError::HfTokenRejected) {
        failure.fix_command_id = HF_LOGIN_COMMAND_ID.to_string();
    }
    vec![failure]
}

// ---- system.bundle (contracts 6.7; M2-20) ----

/// Writes the support bundle to `path`: the path rules, then the allowlist read into a zip in memory, then the zip
/// written under `.partial` and hard-linked to the name (support_bundle.rs). A dry run checks the path only.
pub(crate) async fn bundle(
    context: &CommandContext<'_>,
    arguments: SystemBundleArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let target = check_bundle_path(&arguments.path, &server.paths).map_err(|refusal| vec![refusal])?;
    let path = target.to_string_lossy().into_owned();
    if context.dry_run {
        let result = SystemBundleResult { path, size_bytes: 0 };
        return Ok(sync_result(result_json(&result)));
    }
    let inputs = bundle_inputs(context).await?;
    // Up to `BUNDLE_MAX_BYTES` of file reads and two fsyncs: on a blocking thread, not a runtime worker.
    let written = spawn_blocking(move || write_bundle(&inputs, &target))
        .await
        .map_err(|_| {
            vec![diagnostic(
                CODE_BUNDLE_WRITE_FAILED,
                &[("reason", BUNDLE_TASK_FAILED_REASON)],
            )]
        })?;
    let result = SystemBundleResult {
        path,
        size_bytes: written?,
    };
    Ok(sync_result(result_json(&result)))
}

/// The bundle built and written to `target`; its size.
fn write_bundle(inputs: &BundleInputs, target: &Path) -> Result<u64, Vec<Diagnostic>> {
    let built = build_bundle(inputs, &BundleLimits::default()).map_err(|error| vec![zip_failure(&error)])?;
    write_bundle_file(target, &built.zip_bytes).map_err(|failure| vec![failure])?;
    Ok(built.zip_bytes.len() as u64)
}

/// The answers the bundle computes: `system.status`, `settings.get` of every key, the embedded node's `GetHardware`
/// (a failure is listed as skipped, not the command's failure) and the failed jobs.
async fn bundle_inputs(context: &CommandContext<'_>) -> Result<BundleInputs, Vec<Diagnostic>> {
    let server = context.server;
    let status = status(context, SystemStatusArgs::default()).await?;
    let settings = settings::get(context, SettingsGetArgs::default()).await?;
    let node_id = embedded_node_id(server);
    let hardware = get_hardware_on_node(server, &node_id).await;
    // Only the newest failed jobs of the embedded node are read, not every failed job.
    let filter = JobFilter {
        state: FAILED_JOB_STATE.to_string(),
        node_id: node_id.clone(),
        limit: Some(BUNDLE_FAILED_JOBS as u32),
        ..JobFilter::default()
    };
    let failed_jobs = bundle_failed_jobs(read_jobs(server, &filter)?, &node_id);
    // Without a home folder nothing is written as `~`; every other rule still runs.
    let home_folder = read_path_environment()
        .map(|environment| environment.home.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(BundleInputs {
        paths: server.paths.clone(),
        home_folder,
        created_unix_ms: now_unix_ms(),
        app_version: APP_VERSION.to_string(),
        status: parsed_result(&status),
        settings: parsed_result(&settings),
        hardware,
        failed_jobs,
    })
}

/// A handler's result JSON as a value; this daemon wrote it, so it parses.
fn parsed_result(output: &CommandOutput) -> serde_json::Value {
    serde_json::from_str(&output.result_json).unwrap_or_default()
}

fn zip_failure(error: &FormatsError) -> Diagnostic {
    let reason = match error {
        FormatsError::ZipUnwritable { reason } => reason,
        _ => ZIP_FAILED_REASON,
    };
    diagnostic(CODE_ZIP_UNWRITABLE, &[("reason", reason)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_egress_report_becomes_the_event_the_badge_reads() {
        let report = EgressReport {
            purpose: HF_API_EGRESS_PURPOSE.to_string(),
            host: "huggingface.co".to_string(),
            subject_id: "jrn_1".to_string(),
        };
        let event = egress_event(report);
        assert_eq!(event.event_type, "egress.active");
        assert_eq!(event.event_class, EventClass::Ephemeral as i32);
        let Some(Payload::EgressActive(active)) = event.payload.and_then(|payload| payload.payload) else {
            panic!("not an egress.active payload");
        };
        assert_eq!(active.purpose, HF_API_EGRESS_PURPOSE);
        assert_eq!(active.host, "huggingface.co");
    }

    #[test]
    fn a_missing_token_points_at_hf_login() {
        let failure = hub_failure(&NodeError::HfTokenRejected);
        assert_eq!(failure[0].code, "RRS-N3007");
        assert_eq!(failure[0].fix_command_id, "hf.login");
        let busy = hub_failure(&NodeError::HubUnavailable {
            request: "whoami".to_string(),
            reason: "it answered 429".to_string(),
        });
        assert_eq!(busy[0].code, "RRS-N3014");
        assert!(busy[0].fix_command_id.is_empty());
    }
}
