//! `rastai serve [--headless] [--port N] [--set key=value]` (layout: rust-control-plane.md 9.1): parses its flags
//! and runs the daemon, `rastai_server::daemon::run_daemon`, until it stops. Without `--headless` it also opens the
//! browser signed in once the daemon answers, when `daemon.open_browser` is on (open_ui.rs).

use rastai_core::paths::DataPaths;
use rastai_server::daemon::{DaemonOptions, run_daemon};
use rastai_server::error::server_error_diagnostic;
use rastai_transport::http_client::HttpTarget;

use crate::error::CliError;
use crate::modes::ServeFlags;
use crate::open_ui::open_browser_when_healthy;

/// The kill -9 tests' fake Hugging Face Hub (contracts 15.9): in a debug build, a loopback port the daemon and its
/// embedded node send every Hub request to instead of the Hub; a release build has no code that reads it.
#[cfg(debug_assertions)]
const TEST_HF_HUB_VARIABLE: &str = "RASTAI_TEST_HF_HUB";

/// Runs the daemon until SIGTERM, SIGINT or `system.shutdown`. A daemon that can't start says why, with the
/// diagnostic of its startup error.
pub async fn run_serve(paths: &DataPaths, flags: &ServeFlags, set_flags: &[String]) -> Result<(), CliError> {
    let options = DaemonOptions {
        headless: flags.headless,
        port: flags.port,
        set_flags: set_flags.to_vec(),
        open_browser: !flags.headless,
        hf_hub: test_hf_hub(),
        uv_environments: None,
    };
    if options.open_browser {
        tokio::spawn(open_browser_when_healthy(paths.clone()));
    }
    run_daemon(options)
        .await
        .map_err(|error| CliError::Failed(vec![server_error_diagnostic(&error)]))
}

/// The fake Hub of `RASTAI_TEST_HF_HUB`, in a debug build only (the daemon logs a warning when it takes one). A value
/// that isn't a port is no fake Hub.
#[cfg(debug_assertions)]
fn test_hf_hub() -> Option<HttpTarget> {
    let port = std::env::var(TEST_HF_HUB_VARIABLE).ok()?.parse::<u16>().ok()?;
    Some(HttpTarget::LoopbackHttp { port })
}

/// A release build never sends a Hub request anywhere but the Hub.
#[cfg(not(debug_assertions))]
fn test_hf_hub() -> Option<HttpTarget> {
    None
}
