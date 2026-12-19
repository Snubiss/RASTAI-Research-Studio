//! `rastai doctor` while it waits (contracts 6.7, "Progress"; 4.4): the real `rastai` binary against a fake daemon on
//! a temporary daemon.sock, which speaks the daemon's wire (`/api/health` JSON, binary Connect for `ListCommands`
//! and `Execute`, the `Subscribe` stream's envelopes, filtered by the subscribed event types as the bus does) and
//! plays one self-test:
//!
//! 1. `system.doctor` answers a job, its run and node.
//! 2. `job.get` answers the job `queued` and held with `RRS-H2006`, then refuses once, then answers `RRS-H2006`
//!    again and `RRS-S3001`, then `running`: the CLI prints the hold once, skips the refusal, prints the new code
//!    once, and nothing for the repeat.
//! 3. Once the job runs, the subscription carries the job's start, another run's begun record (not printed), GPU 0's
//!    begun record and verdict, GPU 1's begun record, the node's `job.progress` for the relaunch after GPU 1 timed
//!    out, and the job's end. Variants drop the first stream with `RRS-C0401` and replay on the reopened one, or
//!    end the job while no stream is open.
//! 4. `system.hardware` answers the profile: GPU 0 passed, GPU 1 `RRS-H1003` (its message with a control
//!    character), GPU 2 untested; a variant refuses it. The CLI prints each, and the job's state decides the exit
//!    code. A job that ends from `queued` prints no verdicts.
//!
//! The poll interval is the contract's 2 s, so a run takes about 6 to 10 s. Unix only, like daemon.sock.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use prost::Message;
use rastai_core::versions::{API_PACKAGES, APP_VERSION};
use rastai_core::wire::diagnostic_to_proto;
use rastai_diag::catalog::find_entry;
use rastai_diag::diagnostic::diagnostic;
use rastai_proto::commands::v1::{
    CommandDescriptor, CommandKind, ExecuteRequest, ExecuteResponse, ListCommandsResponse,
};
use rastai_proto::common::v1::{JobState, SelfTestVerdict};
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{
    BusEvent, EventPayload, GpuSelfTestBegun, JobProgress, JobStateChanged, SubscribeRequest,
};
use rastai_server::http::connect::end_of_stream_envelope;
use rastai_transport::local_socket::{LocalStream, accept_local, bind_local_socket};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::runtime::Runtime;
use tokio::sync::Notify;

use common::{run_rastai, test_home};

const END_OF_HEAD: &[u8] = b"\r\n\r\n";
const HEALTH_PATH: &str = "/api/health";
const LIST_COMMANDS_PATH: &str = "/rastai.commands.v1.CommandService/ListCommands";
const EXECUTE_PATH: &str = "/rastai.commands.v1.CommandService/Execute";
const SUBSCRIBE_PATH: &str = "/rastai.events.v1.EventService/Subscribe";
const JOB_ID: &str = "job_doctor";
const RUN_ID: &str = "run_doctor";
const OTHER_RUN_ID: &str = "run_other";
const NODE_ID: &str = "node_local";
const BEGUN_TYPE: &str = "hardware.gpu_self_test_begun";
const TESTED_TYPE: &str = "hardware.gpu_self_tested";
/// A request envelope's flags byte and big-endian u32 length.
const ENVELOPE_HEADER_BYTES: usize = 5;
const RELAUNCH_MESSAGE: &str = "GPU 1 timed out (RRS-H1003); starting the last launch, which records the end";
const TIMED_OUT_MESSAGE: &str = "The self-test on GPU 1 took longer than 60 seconds.";
/// A `job.get` answer the fake refuses (`ok: false`), as a daemon that can't read the row would.
const REFUSED: (&str, &str) = ("refused", "");
/// What `job.get` answers on each call, in order, for a job that runs: held, a refused read, held again (no new
/// line), then held for another reason. Every later call answers the scenario's `later_state`.
const HELD_THEN_RUNNING: &[(&str, &str)] = &[
    ("queued", "RRS-H2006"),
    REFUSED,
    ("queued", "RRS-H2006"),
    ("queued", "RRS-S3001"),
];

/// A running fake daemon. Dropping it stops its runtime and removes the test's home.
struct FakeDaemon {
    runtime: Option<Runtime>,
    home: PathBuf,
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// How the Subscribe streams go.
#[derive(Clone, Copy, PartialEq)]
enum StreamPlan {
    /// One stream carries every event.
    Whole,
    /// The first stream ends with `RRS-C0401` once the job runs; the reopened one carries every event.
    DroppedThenReplayed,
    /// The first stream carries the job's start, then ends with `RRS-C0401`, and the job ends while no
    /// subscription is open: the reopen's `job.get` reads its end.
    DroppedWhileEnding,
}

/// One play of `rastai doctor`.
#[derive(Clone, Copy)]
struct Scenario {
    job_get_answers: &'static [(&'static str, &'static str)],
    /// What `job.get` answers after the list; the first such answer lets the events go.
    later_state: &'static str,
    final_state: JobState,
    /// The state the job leaves for its end: `running`, or `queued` for a job that never ran.
    end_from: JobState,
    streams: StreamPlan,
    hardware_refused: bool,
}

const SELF_TEST_RAN: Scenario = Scenario {
    job_get_answers: HELD_THEN_RUNNING,
    later_state: "running",
    final_state: JobState::Succeeded,
    end_from: JobState::Running,
    streams: StreamPlan::Whole,
    hardware_refused: false,
};

/// What the connections share: the play, how many times `job.get` and Subscribe were asked, whether the job has
/// ended while no stream was open, and the wake-up that starts the events.
struct Script {
    scenario: Scenario,
    job_get_calls: AtomicUsize,
    subscribe_calls: AtomicUsize,
    ended_unseen: AtomicBool,
    events_go: Notify,
}

// ---- The tests ----

fn hold(code: &str) -> String {
    let entry = find_entry(code).unwrap();
    format!("{JOB_ID} queued: {code} {} {}", entry.title, entry.fix_text)
}

/// The lines from the hold to the end of the job, then the verdicts, for a job that ran and succeeded.
fn lines_of_a_run(end_line: &str) -> Vec<String> {
    vec![
        JOB_ID.to_string(),
        hold("RRS-H2006"),
        hold("RRS-S3001"),
        format!("{JOB_ID} running"),
        "GPU 0: testing".to_string(),
        "GPU 0: passed".to_string(),
        "GPU 1: testing".to_string(),
        format!("50% {RELAUNCH_MESSAGE}"),
        end_line.to_string(),
        "GPU 0: passed".to_string(),
        format!("GPU 1: RRS-H1003 {TIMED_OUT_MESSAGE}"),
        "GPU 2: not tested".to_string(),
    ]
}

// The whole wait in text mode, as 6.7 lists it, then the verdicts; a job that succeeded exits 0. A refused job.get
// on the way is skipped, and the poll goes on.
#[test]
fn rastai_doctor_prints_the_hold_each_gpu_the_relaunch_and_the_verdicts() {
    let home = test_home("doctor-follow");
    let _daemon = start_fake_daemon(&home, SELF_TEST_RAN);
    let result = run_rastai(&home, &["doctor"]);
    assert_eq!(result.exit_code, 0, "{result:?}");
    let lines: Vec<&str> = result.stdout.lines().collect();
    assert_eq!(lines, lines_of_a_run(&format!("{JOB_ID} succeeded")), "{result:?}");
}

// A job that failed still lists the verdicts the node applied, and exits 1 (layout 9.5).
#[test]
fn a_failed_self_test_lists_the_verdicts_and_exits_1() {
    let home = test_home("doctor-failed");
    let scenario = Scenario {
        final_state: JobState::Failed,
        ..SELF_TEST_RAN
    };
    let _daemon = start_fake_daemon(&home, scenario);
    let result = run_rastai(&home, &["doctor"]);
    assert_eq!(result.exit_code, 1, "{result:?}");
    let lines: Vec<&str> = result.stdout.lines().collect();
    assert_eq!(lines[lines.len() - 4], format!("{JOB_ID} failed"), "{result:?}");
    assert_eq!(lines[lines.len() - 1], "GPU 2: not tested", "{result:?}");
}

// A stream that drops (RRS-C0401) is reopened with the doctor's event types too, so the records the reopened
// stream replays still print their GPU lines.
#[test]
fn a_reopened_stream_still_carries_the_gpu_records() {
    let home = test_home("doctor-reopened");
    let scenario = Scenario {
        streams: StreamPlan::DroppedThenReplayed,
        ..SELF_TEST_RAN
    };
    let _daemon = start_fake_daemon(&home, scenario);
    let result = run_rastai(&home, &["doctor"]);
    assert_eq!(result.exit_code, 0, "{result:?}");
    let lines: Vec<&str> = result.stdout.lines().collect();
    assert_eq!(lines, lines_of_a_run(&format!("{JOB_ID} succeeded")), "{result:?}");
}

// A job that ends while no stream is open is read with job.get on the reopen: the verdicts still print, and the
// row's state decides the exit code.
#[test]
fn a_job_that_ends_between_streams_still_lists_the_verdicts() {
    let home = test_home("doctor-ended-unseen");
    let scenario = Scenario {
        streams: StreamPlan::DroppedWhileEnding,
        ..SELF_TEST_RAN
    };
    let _daemon = start_fake_daemon(&home, scenario);
    let result = run_rastai(&home, &["doctor"]);
    assert_eq!(result.exit_code, 0, "{result:?}");
    let lines: Vec<&str> = result.stdout.lines().collect();
    let expected = [
        format!("{JOB_ID} running"),
        format!("{JOB_ID} succeeded"),
        "GPU 0: passed".to_string(),
        format!("GPU 1: RRS-H1003 {TIMED_OUT_MESSAGE}"),
        "GPU 2: not tested".to_string(),
    ];
    assert_eq!(lines[lines.len() - expected.len()..], expected, "{result:?}");
}

// A system.hardware that can't be read adds its diagnostic to the end and prints no verdict; the job's state still
// decides the exit code (6.7's reading 4).
#[test]
fn a_refused_hardware_read_is_reported_and_keeps_the_jobs_exit_code() {
    let home = test_home("doctor-hardware-refused");
    let scenario = Scenario {
        hardware_refused: true,
        ..SELF_TEST_RAN
    };
    let _daemon = start_fake_daemon(&home, scenario);
    let result = run_rastai(&home, &["doctor", "--json"]);
    assert_eq!(result.exit_code, 0, "{result:?}");
    let lines: Vec<Value> = json_lines(&result.stdout);
    // The live GPU records carry an event type; a verdict from the final list doesn't.
    let verdicts = lines
        .iter()
        .filter(|line| line.get("tested").is_some() && line.get("event_type").is_none());
    assert_eq!(verdicts.count(), 0, "{lines:?}");
    let last = lines.last().unwrap();
    assert_eq!(last["exit_code"], 0);
    assert_eq!(last["diagnostics"][0]["code"], "RRS-N2001", "{last}");
}

// A job that ended from `queued` tested nothing: the profile's verdicts are an earlier run's, so the CLI says no
// self-test ran instead of listing them, and the exit code is the one for a job that never started (layout 9.5).
#[test]
fn a_job_that_ended_while_queued_says_no_self_test_ran() {
    let home = test_home("doctor-never-ran");
    let scenario = Scenario {
        job_get_answers: &[("queued", "RRS-H2006")],
        later_state: "queued",
        final_state: JobState::Failed,
        end_from: JobState::Queued,
        ..SELF_TEST_RAN
    };
    let _daemon = start_fake_daemon(&home, scenario);
    let result = run_rastai(&home, &["doctor"]);
    assert_eq!(result.exit_code, 5, "{result:?}");
    let lines: Vec<&str> = result.stdout.lines().collect();
    let expected = [
        JOB_ID.to_string(),
        hold("RRS-H2006"),
        format!("{JOB_ID} failed"),
        "no self-test ran: the job ended before it started".to_string(),
    ];
    assert_eq!(lines, expected, "{result:?}");
}

// With --json every line is one JSON object: the GPU records and the verdicts carry their GPU and verdict, and the
// last line is the exit code.
#[test]
fn json_mode_prints_one_object_per_line() {
    let home = test_home("doctor-json");
    let _daemon = start_fake_daemon(&home, SELF_TEST_RAN);
    let result = run_rastai(&home, &["doctor", "--json"]);
    assert_eq!(result.exit_code, 0, "{result:?}");
    let lines = json_lines(&result.stdout);
    let begun: Vec<&Value> = lines.iter().filter(|line| line["event_type"] == BEGUN_TYPE).collect();
    assert_eq!(begun.len(), 2, "the other run's record is left out: {lines:?}");
    let tested = lines.iter().find(|line| line["event_type"] == TESTED_TYPE).unwrap();
    assert_eq!(tested["gpu_index"], 0);
    assert_eq!(tested["usable"], true);
    let holds: Vec<&Value> = lines.iter().filter(|line| line["job"]["state"] == "queued").collect();
    assert_eq!(holds.len(), 2, "{lines:?}");
    let untested = lines
        .iter()
        .find(|line| line["gpu_index"] == 2 && line["tested"] == false)
        .unwrap();
    assert!(untested.get("code").is_none());
    assert_eq!(lines.last().unwrap()["exit_code"], 0);
}

fn json_lines(stdout: &str) -> Vec<Value> {
    stdout.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

// ---- The fake daemon ----

fn start_fake_daemon(home: &Path, scenario: Scenario) -> FakeDaemon {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let socket_path = common::daemon_socket(home);
    let listener = {
        let _entered = runtime.enter();
        bind_local_socket(&socket_path).unwrap()
    };
    let script = Arc::new(Script {
        scenario,
        job_get_calls: AtomicUsize::new(0),
        subscribe_calls: AtomicUsize::new(0),
        ended_unseen: AtomicBool::new(false),
        events_go: Notify::new(),
    });
    runtime.spawn(async move {
        loop {
            let (LocalStream::Unix(stream), _peer) = accept_local(&listener).await.unwrap();
            tokio::spawn(answer_connection(stream, Arc::clone(&script)));
        }
    });
    FakeDaemon {
        runtime: Some(runtime),
        home: home.to_path_buf(),
    }
}

async fn answer_connection(mut stream: UnixStream, script: Arc<Script>) {
    let (path, body) = read_request(&mut stream).await;
    match path.as_str() {
        HEALTH_PATH => {
            let apis: Vec<&str> = API_PACKAGES.to_vec();
            let answer = json!({"status": "ok", "version": APP_VERSION, "apis": apis});
            write_answer(&mut stream, 200, "application/json", answer.to_string().as_bytes()).await;
        }
        LIST_COMMANDS_PATH => {
            let answer = ListCommandsResponse {
                commands: fake_commands(),
            };
            write_answer(&mut stream, 200, "application/proto", &answer.encode_to_vec()).await;
        }
        EXECUTE_PATH => {
            let request = ExecuteRequest::decode(body.as_slice()).unwrap();
            let response = answer_execute(&request, &script);
            write_answer(&mut stream, 200, "application/proto", &response.encode_to_vec()).await;
        }
        SUBSCRIBE_PATH => {
            // The request is one envelope: a flags byte and a length, then the message.
            let request = SubscribeRequest::decode(&body[ENVELOPE_HEADER_BYTES..]).unwrap();
            answer_subscribe(&mut stream, &script, &request.event_types).await;
        }
        _ => write_answer(&mut stream, 404, "text/plain", b"").await,
    }
}

fn fake_commands() -> Vec<CommandDescriptor> {
    let node = json!({
        "type": "object",
        "properties": {"node_id": {"type": "string"}},
        "required": [],
        "additionalProperties": false
    });
    let job = json!({
        "type": "object",
        "properties": {"job_id": {"type": "string"}},
        "required": ["job_id"],
        "additionalProperties": false
    });
    let command = |command_id: &str, kind: CommandKind, schema: &Value| CommandDescriptor {
        command_id: command_id.to_string(),
        kind: kind as i32,
        arguments_schema_json: schema.to_string(),
        ..CommandDescriptor::default()
    };
    vec![
        command("system.doctor", CommandKind::Job, &node),
        command("system.hardware", CommandKind::Sync, &node),
        command("job.get", CommandKind::Sync, &job),
    ]
}

fn answer_execute(request: &ExecuteRequest, script: &Script) -> ExecuteResponse {
    let result = match request.command_id.as_str() {
        "system.doctor" => {
            let result = json!({"node_id": NODE_ID, "backend": "cuda13", "run_id": RUN_ID});
            return ExecuteResponse {
                ok: true,
                job_id: JOB_ID.to_string(),
                result_json: result.to_string(),
                ..ExecuteResponse::default()
            };
        }
        "job.get" => match job_get_answer(script) {
            Some(answer) => answer,
            None => return refusal(),
        },
        "system.hardware" if script.scenario.hardware_refused => return refusal(),
        "system.hardware" => json!({"node_id": NODE_ID, "hardware": hardware_profile_json()}),
        other => panic!("the fake daemon has no {other}"),
    };
    ExecuteResponse {
        ok: true,
        result_json: result.to_string(),
        ..ExecuteResponse::default()
    }
}

/// The next scripted row, or None for a refused read. The first answer past the list lets the events go; once the
/// job has ended while no stream was open, the row says so.
fn job_get_answer(script: &Script) -> Option<Value> {
    let scenario = &script.scenario;
    let call = script.job_get_calls.fetch_add(1, Ordering::SeqCst);
    let (mut state, code) = scenario
        .job_get_answers
        .get(call)
        .copied()
        .unwrap_or((scenario.later_state, ""));
    if call == scenario.job_get_answers.len() {
        script.events_go.notify_one();
    }
    if script.ended_unseen.load(Ordering::SeqCst) {
        state = state_name(scenario.final_state);
    }
    if (state, code) == REFUSED {
        return None;
    }
    let job = json!({"job_id": JOB_ID, "node_id": NODE_ID, "kind": "doctor_selftest", "state": state,
        "error_code": code});
    Some(json!({ "job": job }))
}

fn state_name(state: JobState) -> &'static str {
    match state {
        JobState::Succeeded => "succeeded",
        JobState::Failed => "failed",
        other => panic!("the fake daemon doesn't end a job as {other:?}"),
    }
}

/// A command the daemon couldn't answer: the node is unreachable.
fn refusal() -> ExecuteResponse {
    let unreachable = diagnostic("RRS-N2001", &[("node_id", NODE_ID)]);
    ExecuteResponse {
        ok: false,
        diagnostics: vec![diagnostic_to_proto(&unreachable)],
        ..ExecuteResponse::default()
    }
}

/// The profile `system.hardware` answers, in the protobuf JSON mapping.
fn hardware_profile_json() -> Value {
    json!({
        "gpus": [{"index": 0, "vendor": "nvidia"}, {"index": 1, "vendor": "nvidia"}, {"index": 2, "vendor": "nvidia"}],
        "backend": "cuda13",
        "self_test_unix_ms": "1791700123456",
        "self_tests": [
            {"gpu_index": 0, "usable": true},
            {"gpu_index": 1, "diagnostic": {"code": "RRS-H1003", "severity": "SEVERITY_ERROR",
                "message": format!("{TIMED_OUT_MESSAGE}\u{7}")}}
        ]
    })
}

/// One Subscribe stream, as the scenario plans it. Each sends the head at once; the events wait for the job to run
/// and are only those of the subscribed types, as the daemon's bus filters them.
async fn answer_subscribe(stream: &mut UnixStream, script: &Script, event_types: &[String]) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/connect+proto\r\nTransfer-Encoding: chunked\r\n\r\n";
    stream.write_all(head.as_bytes()).await.unwrap();
    let first = script.subscribe_calls.fetch_add(1, Ordering::SeqCst) == 0;
    let plan = script.scenario.streams;
    if first {
        script.events_go.notified().await;
    }
    if first && plan == StreamPlan::DroppedThenReplayed {
        write_chunk(stream, &events_missed()).await;
        return;
    }
    if first && plan == StreamPlan::DroppedWhileEnding {
        let started = job_event("job.state_changed", Payload::JobStateChanged(job_started()));
        write_events(stream, vec![started], event_types).await;
        script.ended_unseen.store(true, Ordering::SeqCst);
        write_chunk(stream, &events_missed()).await;
        return;
    }
    if plan == StreamPlan::DroppedWhileEnding {
        // The job is over: the CLI reads its end with job.get and hangs up.
        let _ = stream.read(&mut [0; 1]).await;
        return;
    }
    write_events(stream, self_test_events(&script.scenario), event_types).await;
    write_chunk(stream, &end_of_stream_envelope(None)).await;
    let _ = stream.write_all(b"0\r\n\r\n").await;
}

/// The end of a stream whose gap the bus no longer holds: the CLI opens a new one.
fn events_missed() -> Vec<u8> {
    end_of_stream_envelope(Some(&diagnostic("RRS-C0401", &[("sequence", "0")])))
}

async fn write_events(stream: &mut UnixStream, events: Vec<BusEvent>, event_types: &[String]) {
    let subscribed = events
        .into_iter()
        .filter(|event| event_types.contains(&event.event_type));
    for (sequence, mut event) in subscribed.enumerate() {
        event.bus_sequence = sequence as u64 + 1;
        write_chunk(stream, &envelope(&event.encode_to_vec())).await;
    }
}

/// A job that ran: its start, another run's record (not printed), GPU 0's begun record and verdict, GPU 1's begun
/// record, the relaunch, and the end. A job that never ran has only its end.
fn self_test_events(scenario: &Scenario) -> Vec<BusEvent> {
    let end = job_event("job.state_changed", Payload::JobStateChanged(end_of_job(scenario)));
    if scenario.end_from != JobState::Running {
        return vec![end];
    }
    let passed = SelfTestVerdict {
        gpu_index: 0,
        usable: true,
        diagnostic: None,
    };
    let progress = JobProgress {
        fraction: 0.5,
        message: RELAUNCH_MESSAGE.to_string(),
    };
    let begun = |gpu_index: u32| Payload::HardwareGpuSelfTestBegun(GpuSelfTestBegun { gpu_index });
    vec![
        job_event("job.state_changed", Payload::JobStateChanged(job_started())),
        record_event(OTHER_RUN_ID, BEGUN_TYPE, begun(7)),
        record_event(RUN_ID, BEGUN_TYPE, begun(0)),
        record_event(RUN_ID, TESTED_TYPE, Payload::HardwareGpuSelfTested(passed)),
        record_event(RUN_ID, BEGUN_TYPE, begun(1)),
        job_event("job.progress", Payload::JobProgress(progress)),
        end,
    ]
}

fn job_started() -> JobStateChanged {
    JobStateChanged {
        job_id: JOB_ID.to_string(),
        from_state: JobState::Starting as i32,
        to_state: JobState::Running as i32,
        ..JobStateChanged::default()
    }
}

fn end_of_job(scenario: &Scenario) -> JobStateChanged {
    let final_state = scenario.final_state;
    let failure = (final_state == JobState::Failed).then(|| diagnostic("RRS-J3002", &[("job_id", JOB_ID)]));
    JobStateChanged {
        job_id: JOB_ID.to_string(),
        from_state: scenario.end_from as i32,
        to_state: final_state as i32,
        diagnostic: failure.as_ref().map(diagnostic_to_proto),
        ..JobStateChanged::default()
    }
}

/// A run-log record as the daemon publishes it: its subject is the run (contracts 7.2).
fn record_event(run_id: &str, event_type: &str, payload: Payload) -> BusEvent {
    BusEvent {
        event_type: event_type.to_string(),
        subject_id: run_id.to_string(),
        source: format!("job:{JOB_ID}"),
        payload: Some(EventPayload { payload: Some(payload) }),
        ..BusEvent::default()
    }
}

/// A job event: the node's republished progress, or the daemon's state change, both with the job as subject.
fn job_event(event_type: &str, payload: Payload) -> BusEvent {
    BusEvent {
        event_type: event_type.to_string(),
        subject_id: JOB_ID.to_string(),
        source: "daemon".to_string(),
        payload: Some(EventPayload { payload: Some(payload) }),
        ..BusEvent::default()
    }
}

fn envelope(message: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0];
    bytes.extend_from_slice(&(message.len() as u32).to_be_bytes());
    bytes.extend_from_slice(message);
    bytes
}

async fn write_chunk(stream: &mut UnixStream, bytes: &[u8]) {
    let mut chunk = format!("{:x}\r\n", bytes.len()).into_bytes();
    chunk.extend_from_slice(bytes);
    chunk.extend_from_slice(b"\r\n");
    let _ = stream.write_all(&chunk).await;
}

/// Reads one request: the head up to the blank line, then Content-Length bytes of body.
async fn read_request(stream: &mut UnixStream) -> (String, Vec<u8>) {
    let mut bytes = Vec::new();
    let head_length = loop {
        if let Some(position) = bytes
            .windows(END_OF_HEAD.len())
            .position(|window| window == END_OF_HEAD)
        {
            break position + END_OF_HEAD.len();
        }
        let mut buffer = [0; 4096];
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "the CLI closed the connection mid-request");
        bytes.extend_from_slice(&buffer[..count]);
    };
    let head = String::from_utf8(bytes[..head_length].to_vec()).unwrap();
    let path = head.split(' ').nth(1).unwrap().to_string();
    let body_length: usize = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, value)| value.trim().parse().unwrap());
    while bytes.len() < head_length + body_length {
        let mut buffer = [0; 4096];
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "the CLI closed the connection mid-body");
        bytes.extend_from_slice(&buffer[..count]);
    }
    (path, bytes[head_length..head_length + body_length].to_vec())
}

async fn write_answer(stream: &mut UnixStream, status: u16, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.shutdown().await;
}
