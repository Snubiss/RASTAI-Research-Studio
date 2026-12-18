//! `system.doctor` (contracts 6.7; 4.4, "The `doctor_selftest` job"; platform flow 1.6): a job command that starts
//! the numerical self-test of a node's GPUs, or answers with the node's live one.
//!
//! The node is the one named, or the embedded node when the name is empty (`RRS-N0008` for a node the daemon
//! doesn't know). The daemon asks the node for its hardware first, so a node it can't reach fails with the link's
//! own code and the answer names the node's backend, the environment the self-test runs in. A dry run stops there:
//! it starts nothing and writes nothing. Otherwise the job is submitted under `Scheduler.launch_lock`, unless the
//! node already has a live `doctor_selftest` job, which is the answer instead (scheduler/self_tests.rs). The
//! verdicts are not in the result: they come as `hardware.gpu_self_tested` events and in the node's profile.
//!
//! Its own file rather than a part of system.rs: M2-20 part A builds `system.bundle` there at the same time.

use rastai_core::commands::output::CommandOutput;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_formats::commands::result_json;
use rastai_formats::commands::system::{SystemDoctorArgs, SystemDoctorResult};

use crate::commands::context::CommandContext;
use crate::nodes::node_links::{embedded_node_id, get_hardware_on_node, node_is_known};
use crate::scheduler::self_tests::submit_self_test;

const CODE_NO_SUCH_NODE: &str = "RRS-N0008";

/// Starts the node's self-test, or answers with its live one (see the top).
pub(crate) async fn doctor(
    context: &CommandContext<'_>,
    arguments: SystemDoctorArgs,
) -> Result<CommandOutput, Vec<Diagnostic>> {
    let server = context.server;
    let node_id = if arguments.node_id.is_empty() {
        embedded_node_id(server)
    } else {
        arguments.node_id
    };
    if !node_is_known(server, &node_id) {
        return Err(vec![diagnostic(CODE_NO_SUCH_NODE, &[("node_id", &node_id)])]);
    }
    let hardware = get_hardware_on_node(server, &node_id)
        .await
        .map_err(|problem| vec![problem])?;
    let backend = hardware.hardware.map(|profile| profile.backend).unwrap_or_default();
    if context.dry_run {
        return Ok(answer(node_id, backend, String::new(), String::new()));
    }
    let submitted = submit_self_test(server, &node_id, &context.project_id).await?;
    Ok(answer(node_id, backend, submitted.run_id, submitted.job_id))
}

fn answer(node_id: String, backend: String, run_id: String, job_id: String) -> CommandOutput {
    let result = SystemDoctorResult {
        node_id,
        backend,
        run_id,
    };
    CommandOutput {
        result_json: result_json(&result),
        job_id,
        ..CommandOutput::default()
    }
}
