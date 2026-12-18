//! Fuzz target for the readers of what an environment sync prints (contracts 12.5, ADR-0037). uv's stderr and the
//! check's stdout come from processes running downloaded code, so they are untrusted: arbitrary input must never panic
//! a reader, and what a reader accepts must be safe to show and to store:
//!
//! - the first byte picks a reader (a uv line, a check line, a bounded line read) and the rest is its input;
//!   `rastai_node::environments::check_environment_output` holds the checks and returns the first broken promise;
//! - a uv line becomes a printable message of at most 200 characters with no control character;
//! - a check line the reader accepts has bounded text and at most 64 devices.

#![no_main]

use libfuzzer_sys::fuzz_target;
use rastai_node::environments::check_environment_output;

fuzz_target!(|bytes: &[u8]| {
    if let Err(problem) = check_environment_output(bytes) {
        panic!("environment output broke a promise: {problem}");
    }
});
