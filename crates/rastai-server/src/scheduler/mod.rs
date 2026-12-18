//! Job scheduling (layout: rust-control-plane.md 8.1; flows/platform.md 5.1): the queue, which node a job runs on,
//! and its launch, the jobs held for their environment, and the daemon's own `daemon_task` jobs (M2-19). Chains (M5)
//! join with their milestone.
//!
//! This file is a list of `pub mod` lines (contracts 12.2).

pub mod daemon_tasks;
pub mod downloads;
pub mod environment_holds;
pub mod launch;
pub mod placement;
pub mod queue;
pub mod self_tests;
