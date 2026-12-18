//! `system.hardware`, `system.env.list` and `system.env.install` (contracts 6.6; flows/platform.md 1.1–1.3), on a
//! node reached through `nodes/` only.
//!
//! - **The node.** `node_id` empty means the embedded node; an id this daemon doesn't know is `RRS-N0008`; a node it
//!   can't reach fails with the link's own code. Each command makes one `GetHardware` call, now.
//! - **`system.hardware`** answers the node's live `HardwareProfile` with its last self-test verdicts; the profile's
//!   notes are its own fields, never the command's warnings.
//! - **`system.env.list`** answers `GetHardwareResponse.environments` in the node's order: one entry per id, the
//!   folder the node would run its jobs in, ready or not (4.4).
//! - **`system.env.install`** plans from the listed entry: its lock hash, `ready`, the expected download as
//!   `size_bytes`, the telemetry's free disk, and whether the download plus `storage.free_space_margin_bytes` fits. A
//!   backend the node doesn't list is `RRS-N0004`, dry run or not. A dry run stops at the plan and changes nothing.
//!   A real run that wouldn't fit and isn't ready is `RRS-S3001` before any job; otherwise it starts the
//!   `daemon_task` job that holds `EnsureEnvironment` (scheduler/daemon_tasks.rs), whose id is in the response.

use rastai_core::commands::output::CommandOutput;
use rastai_core::paths::environments_dir;
use rastai_core::proto_json::{environment_info_to_json, hardware_profile_to_json};
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_formats::commands::result_json;
use rastai_formats::commands::system::{
    SystemEnvInstallArgs, SystemEnvInstallResult, SystemEnvListArgs, SystemEnvListResult, SystemHardwareArgs,
    SystemHardwareResult,
};
use rastai_formats::documents::plans::EnvironmentInstallPlan;
use rastai_proto::node::v1::{EnsureEnvironmentRequest, GetHardwareResponse};
use rastai_store::error::{StoreError, store_error_diagnostic};

use crate::commands::context::{CommandContext, sync_result};
use crate::commands::handlers::model::daemon_node_settings;
use crate::nodes::node_links::{embedded_node_id, get_hardware_on_node, node_is_known};
use crate::scheduler::daemon_tasks::start_environment_install;
use crate::server_state::Server;

const CODE_NO_SUCH_NODE: &str = "RRS-N0008";
const CODE_NOT_PROVIDED: &str = "RRS-N0004";

/// The node's live hardware profile (contracts 6.6).
pub(crate) async fn hardware(
    context: &CommandContext<'_>,
    arguments: SystemHardwareArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let node_id = known_node_id(context.server, &arguments.node_id)?;
    let answer = node_hardware(context.server, &node_id).await?;
    let profile = answer.hardware.unwrap_or_default();
    let result = SystemHardwareResult {
        node_id,
        hardware: hardware_profile_to_json(&profile),
    };
    Ok(sync_result(result_json(&result)))
}

/// The environments the node can run jobs in, ready or not, in its order (contracts 6.6).
pub(crate) async fn env_list(
    context: &CommandContext<'_>,
    arguments: SystemEnvListArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let node_id = known_node_id(context.server, &arguments.node_id)?;
    let answer = node_hardware(context.server, &node_id).await?;
    let result = SystemEnvListResult {
        environments: answer.environments.iter().map(environment_info_to_json).collect(),
    };
    Ok(sync_result(result_json(&result)))
}

/// Plans an install, then on a real run starts its `daemon_task` job (see the top).
pub(crate) async fn env_install(
    context: &CommandContext<'_>,
    arguments: SystemEnvInstallArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let node_id = known_node_id(server, &arguments.node_id)?;
    let answer = node_hardware(server, &node_id).await?;
    let margin_bytes = daemon_node_settings(server).free_space_margin_bytes;
    let plan = install_plan(&answer, &arguments.backend, margin_bytes)
        .ok_or_else(|| vec![not_listed(&node_id, &arguments.backend)])?;
    if context.dry_run {
        return Ok(sync_result(result_json(&SystemEnvInstallResult { plan })));
    }
    if !plan.ready && !plan.enough_space {
        return Err(vec![not_enough_space(server, &plan, margin_bytes)]);
    }
    let request = EnsureEnvironmentRequest {
        environment_id: plan.environment_id.clone(),
        lock_hash: plan.lock_hash.clone(),
        ..EnsureEnvironmentRequest::default()
    };
    let job_id = start_environment_install(server, &node_id, request).await?;
    Ok(CommandOutput {
        result_json: result_json(&SystemEnvInstallResult { plan }),
        job_id,
        ..CommandOutput::default()
    })
}

/// The plan for `backend` from the node's answer; None when the node doesn't list it (environment ids are the
/// backend names, contracts 8.6).
pub fn install_plan(answer: &GetHardwareResponse, backend: &str, margin_bytes: u64) -> Option<EnvironmentInstallPlan> {
    let listed = answer.environments.iter().find(|info| info.environment_id == backend)?;
    let free_bytes = answer
        .telemetry
        .as_ref()
        .map(|telemetry| telemetry.disk_free_bytes)
        .unwrap_or(0);
    let needed = listed.expected_download_bytes.checked_add(margin_bytes);
    Some(EnvironmentInstallPlan {
        environment_id: backend.to_string(),
        backend: backend.to_string(),
        lock_hash: listed.lock_hash.clone(),
        size_bytes: listed.expected_download_bytes,
        free_bytes,
        ready: listed.ready,
        enough_space: needed.is_some_and(|needed| needed <= free_bytes),
    })
}

/// The node the arguments name: the embedded one when empty; `RRS-N0008` for one this daemon doesn't know.
fn known_node_id(server: &Server, node_id: &str) -> Result<String, Vec<Diagnostic>> {
    if node_id.is_empty() {
        return Ok(embedded_node_id(server));
    }
    if !node_is_known(server, node_id) {
        return Err(vec![diagnostic(CODE_NO_SUCH_NODE, &[("node_id", node_id)])]);
    }
    Ok(node_id.to_string())
}

async fn node_hardware(server: &Server, node_id: &str) -> Result<GetHardwareResponse, Vec<Diagnostic>> {
    get_hardware_on_node(server, node_id)
        .await
        .map_err(|problem| vec![problem])
}

fn not_listed(node_id: &str, backend: &str) -> Diagnostic {
    let capability = format!("environment {backend}");
    diagnostic(CODE_NOT_PROVIDED, &[("node_id", node_id), ("capability", &capability)])
}

/// `RRS-S3001` for the node's environments folder, with the plan's numbers.
fn not_enough_space(server: &Server, plan: &EnvironmentInstallPlan, margin_bytes: u64) -> Diagnostic {
    let error = StoreError::NotEnoughFreeSpace {
        path: environments_dir(&server.paths),
        needed_bytes: plan.size_bytes,
        margin_bytes,
        free_bytes: plan.free_bytes,
    };
    store_error_diagnostic(&error)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rastai_proto::common::v1::NodeTelemetry;
    use rastai_proto::node::v1::EnvironmentInfo;

    fn answer(free_bytes: u64, environments: Vec<EnvironmentInfo>) -> GetHardwareResponse {
        GetHardwareResponse {
            hardware: None,
            telemetry: Some(NodeTelemetry {
                disk_free_bytes: free_bytes,
                ..NodeTelemetry::default()
            }),
            environments,
        }
    }

    fn missing_cpu(expected_download_bytes: u64) -> EnvironmentInfo {
        EnvironmentInfo {
            environment_id: "cpu".to_string(),
            lock_hash: "blake3:abc".to_string(),
            expected_download_bytes,
            ..EnvironmentInfo::default()
        }
    }

    #[test]
    fn the_plan_comes_from_the_listed_environment_and_the_free_disk() {
        let plan = install_plan(&answer(1000, vec![missing_cpu(700)]), "cpu", 300).unwrap();
        assert_eq!(
            plan,
            EnvironmentInstallPlan {
                environment_id: "cpu".to_string(),
                backend: "cpu".to_string(),
                lock_hash: "blake3:abc".to_string(),
                size_bytes: 700,
                free_bytes: 1000,
                ready: false,
                enough_space: true,
            }
        );
        let short = install_plan(&answer(999, vec![missing_cpu(700)]), "cpu", 300).unwrap();
        assert!(!short.enough_space, "700 + 300 doesn't fit in 999");
        let overflow = install_plan(&answer(u64::MAX, vec![missing_cpu(u64::MAX)]), "cpu", 1).unwrap();
        assert!(!overflow.enough_space, "a sum past u64 never fits");
        assert!(install_plan(&answer(1000, vec![missing_cpu(700)]), "rocm", 0).is_none());
    }
}
