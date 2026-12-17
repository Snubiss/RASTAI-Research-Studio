//! Python jobs in their own process groups (layout: rust-node-gateway-proto.md section 7.4), and the node-native
//! `download` job (download_job.rs, 7.9). Read supervisor.rs first: it owns the job table and the order of a job's
//! life; the other files are its parts.

pub mod download_job;
pub mod exit_cause;
pub mod job_file;
pub mod log_lines;
pub mod reattach;
pub mod signals;
pub mod spawn;
pub mod supervisor;
