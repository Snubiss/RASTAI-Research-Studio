//! Python jobs in their own process groups (layout: rust-node-gateway-proto.md section 7.4), and the node-native
//! `download` job (download_job.rs, 7.9), and the `doctor_selftest` job's launches (self_test.rs, contracts 4.4). Read supervisor.rs first: it owns the job table and the order of a job's
//! life; the other files are its parts.

pub mod download_job;
pub mod exit_cause;
pub mod job_file;
pub mod log_lines;
pub mod reattach;
pub mod self_test;
pub mod signals;
pub mod spawn;
pub mod supervisor;
