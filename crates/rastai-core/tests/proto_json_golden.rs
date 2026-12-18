//! proto_json.rs against the golden messages (contracts 4, 12.5): the message each golden in
//! `fixtures/proto-golden/` holds, written by proto_json.rs, equals its `.json` golden, which protobuf-es and
//! Python's json_format agree on (`packages/proto/src/golden.test.js`, `python/rastai_proto/tests/test_golden.py`).
//! rastai-core doesn't depend on prost, so the messages are built here with the golden's values; rastai-proto's own
//! test checks that the `.json` and `.binpb` goldens are the same message. Every field of a golden is set, so a field
//! proto_json.rs forgets or spells differently fails here. Fields at their default are left out.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use rastai_core::proto_json::{
    diagnostic_from_json, diagnostic_to_json, download_finished_from_json, download_finished_to_json,
    environment_info_to_json, hardware_fingerprint_to_json, hardware_profile_from_json, hardware_profile_to_json,
    job_spec_from_json, job_spec_to_json, node_telemetry_to_json,
};
use rastai_proto::common::v1::{
    Diagnostic, GpuInfo, GpuTelemetry, HardwareFingerprint, HardwareProfile, LeaseClass, NodeTelemetry, ProcessVram,
    ResourceRequest, SelfTestVerdict, Severity,
};
use rastai_proto::node::v1::{EnvironmentInfo, JobKind, JobSpec};
use serde_json::{Value, json};

const JOB_SPEC_GOLDEN: &str = "fixtures/proto-golden/node/JobSpec.json";
const HARDWARE_PROFILE_GOLDEN: &str = "fixtures/proto-golden/common/HardwareProfile.json";
const NODE_TELEMETRY_GOLDEN: &str = "fixtures/proto-golden/common/NodeTelemetry.json";
const HARDWARE_FINGERPRINT_GOLDEN: &str = "fixtures/proto-golden/common/HardwareFingerprint.json";
const DRIVER: &str = "580.82.09";
const DIAGNOSTIC_GOLDEN: &str = "fixtures/proto-golden/common/Diagnostic.json";
const DOWNLOAD_FINISHED_GOLDEN: &str = "fixtures/proto-golden/events/DownloadFinished.json";
const ENVIRONMENT_INFO_GOLDEN: &str = "fixtures/proto-golden/node/EnvironmentInfo.json";

fn golden_json(golden: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(golden);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The message of fixtures/proto-golden/node/JobSpec.json.
fn golden_job_spec() -> JobSpec {
    JobSpec {
        job_id: "job_01JA2B3C4D5E6F7G8H9J0K1M2Q".to_string(),
        run_id: "run_01JA2B3C4D5E6F7G8H9J0K1M2S".to_string(),
        kind: JobKind::Eval as i32,
        environment_id: "cuda13".to_string(),
        entry: "rastai_eval.suite_job:run_suite_job".to_string(),
        arguments_json: r#"{"suite":"evals/pinned.rrseval","model_ref":"hf:google/gemma-3-1b-it@main"}"#.to_string(),
        resources: Some(ResourceRequest {
            gpu_indices: vec![0, 1],
            vram_bytes: 30_064_771_072,
            vram_bytes_per_gpu: vec![12_884_901_888, 17_179_869_184],
            lease_class: LeaseClass::Pinned as i32,
            cpu_count: 8,
            ram_bytes: 34_359_738_368,
            sandbox_count: 4,
            may_reclaim_evictable: Some(false),
        }),
        network_hosts: vec!["db.lab.internal".to_string()],
        data_policy: "trusted-remote".to_string(),
        checkpoint_policy_json: r#"{"every_steps":500,"keep_last":3}"#.to_string(),
        plugin_id: "evaluation".to_string(),
    }
}

fn golden_gpu(index: u32, name: &str, architecture: &str, vram_bytes: u64) -> GpuInfo {
    GpuInfo {
        index,
        name: name.to_string(),
        architecture: architecture.to_string(),
        vram_bytes,
        vendor: "nvidia".to_string(),
        driver_version: DRIVER.to_string(),
    }
}

/// The message of fixtures/proto-golden/common/HardwareProfile.json.
fn golden_hardware_profile() -> HardwareProfile {
    HardwareProfile {
        cpu_model: "AMD Ryzen 9 7950X 16-Core Processor".to_string(),
        cpu_count: 32,
        ram_total_bytes: 68_719_476_736,
        disk_free_bytes: 1_099_511_627_776,
        gpus: vec![
            golden_gpu(1, "NVIDIA GeForce RTX 5080", "sm_120", 17_094_934_528),
            golden_gpu(2, "NVIDIA GeForce RTX 3090", "sm_86", 25_769_803_776),
        ],
        driver_version: DRIVER.to_string(),
        backend: "cuda13".to_string(),
        self_test_unix_ms: 1_791_700_123_456,
        self_tests: vec![
            SelfTestVerdict {
                gpu_index: 1,
                usable: true,
                diagnostic: Some(Diagnostic {
                    code: "RRS-H1004".to_string(),
                    severity: Severity::Warning as i32,
                    message: "Decode graph capture failed on GPU 1; eager decode is used there.".to_string(),
                    path: "hardware_profile.json#/self_tests/0".to_string(),
                    fix_text: "Update the GPU driver, then run the hardware check again.".to_string(),
                    fix_command_id: "system.doctor".to_string(),
                    fix_arguments_json: "{\"node_id\":\"\"}".to_string(),
                }),
            },
            SelfTestVerdict {
                gpu_index: 2,
                usable: true,
                diagnostic: Some(Diagnostic {
                    code: "RRS-H1004".to_string(),
                    severity: Severity::Warning as i32,
                    message: "Decode graph capture failed on GPU 2; eager decode is used there.".to_string(),
                    path: "hardware_profile.json#/self_tests/1".to_string(),
                    fix_text: "Update the GPU driver, then run the hardware check again.".to_string(),
                    fix_command_id: "system.doctor".to_string(),
                    fix_arguments_json: "{\"node_id\":\"\"}".to_string(),
                }),
            },
        ],
    }
}

#[test]
fn the_job_spec_golden_writes_its_json_golden() {
    assert_eq!(job_spec_to_json(&golden_job_spec()), golden_json(JOB_SPEC_GOLDEN));
}

// A restarted node reads job.json's job_spec back (M1-45): the golden decodes to the golden message, and a spec
// written by job_spec_to_json reads back the same.
#[test]
fn the_job_spec_json_golden_reads_back_as_its_message() {
    assert_eq!(job_spec_from_json(&golden_json(JOB_SPEC_GOLDEN)), Ok(golden_job_spec()));
    let unset = JobSpec {
        resources: Some(ResourceRequest::default()),
        kind: 99,
        ..JobSpec::default()
    };
    assert_eq!(job_spec_from_json(&job_spec_to_json(&unset)), Ok(unset));
}

// The mapping lets a writer put a 64-bit integer as a number and an enum as its number; a field of another type
// reads as its default, and a value that isn't an object is no JobSpec.
#[test]
fn the_decode_takes_what_the_mapping_allows_and_defaults_the_rest() {
    let written = json!({
        "job_id": "job_a",
        "kind": 4,
        "resources": { "vram_bytes": 1024, "lease_class": "LEASE_CLASS_PINNED", "cpu_count": "8" },
        "network_hosts": "not a list",
        "plugin_id": 7
    });
    let spec = job_spec_from_json(&written).unwrap();
    assert_eq!(spec.job_id, "job_a");
    assert_eq!(spec.kind, 4);
    let resources = spec.resources.unwrap();
    assert_eq!(resources.vram_bytes, 1024);
    assert_eq!(resources.lease_class, LeaseClass::Pinned as i32);
    assert_eq!(resources.cpu_count, 8);
    assert!(spec.network_hosts.is_empty());
    assert_eq!(spec.plugin_id, "");
    assert!(job_spec_from_json(&json!([1, 2])).is_err());
    assert_eq!(job_spec_from_json(&json!({})), Ok(JobSpec::default()));
}

#[test]
fn the_hardware_profile_golden_writes_its_json_golden() {
    assert_eq!(
        hardware_profile_to_json(&golden_hardware_profile()),
        golden_json(HARDWARE_PROFILE_GOLDEN)
    );
}

// The node reads its hardware_profile.json back at start (M2-20, contracts 4.4): the golden decodes to the golden
// message, every verdict and its diagnostic included, and a profile at its defaults reads back the same.
#[test]
fn the_hardware_profile_json_golden_reads_back_as_its_message() {
    let golden = golden_hardware_profile();
    assert_eq!(
        hardware_profile_from_json(&golden_json(HARDWARE_PROFILE_GOLDEN)),
        Ok(golden)
    );
    let unusable = HardwareProfile {
        self_tests: vec![SelfTestVerdict {
            gpu_index: 3,
            usable: false,
            diagnostic: None,
        }],
        ..HardwareProfile::default()
    };
    assert_eq!(
        hardware_profile_from_json(&hardware_profile_to_json(&unusable)),
        Ok(unusable)
    );
    assert!(hardware_profile_from_json(&json!("not an object")).is_err());
}

// A verdict's `diagnostic` that isn't an object (a damaged or hand-edited hardware_profile.json) reads as no
// diagnostic: the verdict keeps its GPU and `usable`, and the profile still loads (#370).
#[test]
fn a_verdict_whose_diagnostic_isnt_an_object_reads_as_none() {
    for not_an_object in [
        json!("RRS-H1002"),
        json!(7),
        json!(["RRS-H1002"]),
        json!(true),
        Value::Null,
    ] {
        let profile = json!({"self_tests": [{"gpu_index": 1, "usable": false, "diagnostic": not_an_object}]});
        let read = hardware_profile_from_json(&profile).unwrap();
        let expected = SelfTestVerdict {
            gpu_index: 1,
            usable: false,
            diagnostic: None,
        };
        assert_eq!(read.self_tests, vec![expected], "{not_an_object}");
    }
}

/// The message of fixtures/proto-golden/common/HardwareFingerprint.json.
fn golden_hardware_fingerprint() -> HardwareFingerprint {
    HardwareFingerprint {
        environment_hash: "blake3:6d0b1f4e3a2c5b7d9e8f0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f".to_string(),
        gpus: vec![golden_gpu(1, "NVIDIA GeForce RTX 5080", "sm_120", 17_094_934_528)],
        driver_version: DRIVER.to_string(),
        backend_version: "13.0".to_string(),
        torch_version: "2.14.1+cu130".to_string(),
        dtype: "bfloat16".to_string(),
        quantization: "q4_k_m".to_string(),
        attention_kernel: "flash".to_string(),
        seed: 18_446_744_073_709_551_557,
        deterministic: true,
    }
}

#[test]
fn the_hardware_fingerprint_golden_writes_its_json_golden() {
    assert_eq!(
        hardware_fingerprint_to_json(&golden_hardware_fingerprint()),
        golden_json(HARDWARE_FINGERPRINT_GOLDEN)
    );
}

/// The message of fixtures/proto-golden/common/NodeTelemetry.json.
fn golden_node_telemetry() -> NodeTelemetry {
    NodeTelemetry {
        sampled_unix_ms: 1_791_700_000_123,
        gpus: vec![GpuTelemetry {
            gpu_index: 1,
            utilization_percent: 87,
            vram_used_bytes: 12_884_901_888,
            vram_total_bytes: 17_094_934_528,
            temperature_celsius: 61.5,
            power_watts: 212.25,
            processes: vec![ProcessVram {
                pid: 48213,
                vram_bytes: 7_516_192_768,
            }],
        }],
        ram_used_bytes: 21_474_836_480,
        ram_total_bytes: 68_719_476_736,
        disk_free_bytes: 1_099_511_627_776,
    }
}

#[test]
fn the_node_telemetry_golden_writes_its_json_golden() {
    assert_eq!(
        node_telemetry_to_json(&golden_node_telemetry()),
        golden_json(NODE_TELEMETRY_GOLDEN)
    );
}

// A float is written as its shortest decimal, the way protobuf-es and Python write a float field.
#[test]
fn a_float_is_written_as_its_shortest_decimal() {
    let telemetry = NodeTelemetry {
        gpus: vec![GpuTelemetry {
            temperature_celsius: 0.1,
            ..GpuTelemetry::default()
        }],
        ..NodeTelemetry::default()
    };
    assert_eq!(
        node_telemetry_to_json(&telemetry),
        json!({"gpus": [{"temperature_celsius": 0.1}]})
    );
}

#[test]
fn defaults_are_left_out() {
    assert_eq!(job_spec_to_json(&JobSpec::default()), json!({}));
    assert_eq!(hardware_profile_to_json(&HardwareProfile::default()), json!({}));
    assert_eq!(node_telemetry_to_json(&NodeTelemetry::default()), json!({}));
}

// `optional bool may_reclaim_evictable` set to true is still written, and unset is left out (unset reads as true).
#[test]
fn an_optional_field_is_written_only_when_set() {
    let set = JobSpec {
        resources: Some(ResourceRequest {
            may_reclaim_evictable: Some(true),
            ..ResourceRequest::default()
        }),
        ..JobSpec::default()
    };
    let unset = JobSpec {
        resources: Some(ResourceRequest::default()),
        ..JobSpec::default()
    };
    assert_eq!(
        job_spec_to_json(&set),
        json!({ "resources": { "may_reclaim_evictable": true } })
    );
    assert_eq!(job_spec_to_json(&unset), json!({ "resources": {} }));
}

// An enum number this build doesn't know is written as the number, as the mapping says.
#[test]
fn an_unknown_enum_number_is_written_as_the_number() {
    let spec = JobSpec {
        kind: 99,
        ..JobSpec::default()
    };
    assert_eq!(job_spec_to_json(&spec), json!({ "kind": 99 }));
}

// A download's final job.json keeps its last_error and download_finished as protobuf JSON (contracts 8.4, M2-19):
// each golden reads back as a message with every field set, and writes back as the golden itself.
#[test]
fn the_diagnostic_and_download_finished_goldens_read_and_write_back() {
    let diagnostic_golden = golden_json(DIAGNOSTIC_GOLDEN);
    let diagnostic = diagnostic_from_json(&diagnostic_golden).unwrap();
    assert_eq!(diagnostic.severity, Severity::Error as i32);
    assert_eq!(diagnostic_to_json(&diagnostic), diagnostic_golden);
    let finished_golden = golden_json(DOWNLOAD_FINISHED_GOLDEN);
    let finished = download_finished_from_json(&finished_golden).unwrap();
    assert!(finished.ok && finished.gated && finished.fetched_every_file);
    assert_eq!(finished.size_bytes, 1_199_000_000);
    assert_eq!(finished.diagnostic.as_ref().unwrap().code, "RRS-N3010");
    assert_eq!(download_finished_to_json(&finished), finished_golden);
    assert!(download_finished_from_json(&json!("not an object")).is_none());
}

// `system.env.list` writes each entry in the mapping (M2-19 part B): the golden message writes its golden, and an
// entry that isn't ready leaves its empty fields and `ready` out.
#[test]
fn the_environment_info_golden_writes_its_json_golden() {
    let info = EnvironmentInfo {
        environment_id: "cuda13".to_string(),
        lock_hash: "blake3:a76c73298caa55e868782537caf9ea82e9b405937d255601e006956bb886b133".to_string(),
        path: "/home/user/.local/share/rastai/envs/cuda13-a76c73298caa/".to_string(),
        python_version: "3.12.11".to_string(),
        torch_version: "2.8.0+cu130".to_string(),
        size_bytes: 5_584_123_904,
        ready: true,
        expected_download_bytes: 5_529_563_136,
    };
    assert_eq!(environment_info_to_json(&info), golden_json(ENVIRONMENT_INFO_GOLDEN));
    let missing = EnvironmentInfo {
        environment_id: "cpu".to_string(),
        expected_download_bytes: 7,
        ..EnvironmentInfo::default()
    };
    assert_eq!(
        environment_info_to_json(&missing),
        json!({"environment_id": "cpu", "expected_download_bytes": "7"})
    );
}
