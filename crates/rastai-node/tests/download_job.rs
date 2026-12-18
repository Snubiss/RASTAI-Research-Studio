//! The node-native `download` job (contracts 4.4 "The node-native download job"; layout rust-node-gateway-proto.md
//! 7.9; platform flow 1.5): a node started with `StartJob` of kind `download` against the local fake Hub
//! (fixtures/hf-server/fake_hub.rs), with the daemon's side of the link standing in for `GetSecret`.
//!
//! - **The happy path**: the files land in the standard cache layout, progress on WatchLive only grows and ends at the
//!   total, and `JobInfo.download_finished` names the repository, the commit, the size and the model hash.
//! - **The token** goes to the Hub and never to the CDN a redirect names; an empty answer means no `Authorization`
//!   at all; a value that expires within the renew margin is asked for again; the answer's code is the note. It is
//!   never in job.json, a live event, a `JobInfo` or the log.
//! - **Refusals**: a gated repository without access (`RRS-N3005` with its fix), a missing one (`RRS-N3004`), a
//!   wrong hash (`RRS-N3003`), a redirect with no target (`RRS-N3013`, never retried), offline mode by setting or by
//!   `HF_HUB_OFFLINE` (`RRS-N3006`, no request at all), and arguments that aren't a repository download.
//! - **Cancel** stops the transfer at once and keeps the `.incomplete` file.
//! - **kill -9 of the node mid-file**: the node runs as a process of its own (this binary started again with
//!   `RASTAI_TEST_NODE_FOLDER` set, as in reattach.rs). After the restart the old job is `failed` with `RRS-J3007`, and
//!   the same download submitted again resumes with a Range request from the `.incomplete` size.
//!
//! Unix only: the node serves a Unix socket and the snapshot links are symbolic links.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

// This binary uses only some of the fake's answers.
#[allow(dead_code)]
#[path = "../../../fixtures/hf-server/fake_hub.rs"]
mod fake_hub;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

use common::{
    NvidiaSmi, SecretAnswer, TestFolder, machine_from_fixture, new_test_folder, paired_daemon_handshake,
    start_fake_hub, start_node, test_node_options, test_paths,
};
use fake_hub::{FakeFile, FakeHub, FakeRepo, GatedAccess, Redirect, patterned_bytes, sha256_hex};
use rastai_core::ids::{IdPrefix, new_id};
use rastai_core::paths::{node_hub_socket_path, node_socket_path, run_dir};
use rastai_core::proto_json::download_finished_from_json;
use rastai_core::states::is_terminal_job_state;
use rastai_core::wire::diagnostic_to_proto;
use rastai_diag::diagnostic::diagnostic;
use rastai_diag::logger::{LogLevel, LoggerSettings, init_logger};
use rastai_formats::byte_source::SliceSource;
use rastai_formats::hashing::model_hash;
use rastai_node::downloads::{DOWNLOAD_RETRY_LIMIT, RetryPolicy};
use rastai_node::hf_cache;
use rastai_node::jobs::download_job::{DownloadJobOptions, HF_TOKEN_RENEW_MARGIN_SECONDS, HF_TOKEN_RETRY_SECONDS};
use rastai_node::jobs::job_file::JOB_FILE;
use rastai_node::node::{NodeOptions, run_node};
use rastai_proto::common::v1::JobState;
use rastai_proto::node::v1::live_event::Payload;
use rastai_proto::node::v1::node_service_client::NodeServiceClient;
use rastai_proto::node::v1::{
    JobInfo, JobKind, JobSignal, JobSpec, ListJobsRequest, LiveEvent, SignalJobRequest, WatchLiveRequest,
};
use rastai_transport::grpc_channel::connect_grpc_channel;
use rastai_transport::http_client::HttpTarget;
use tonic::transport::Channel;

const TEST_FOLDER_PREFIX: &str = "rndj";
const HARDWARE_FIXTURE: &str = "no_gpu";
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
const MODEL: &str = "acme/tiny-model";
const MISSING_MODEL: &str = "acme/no-such-model";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const REVISION: &str = "main";
const CONFIG_NAME: &str = "config.json";
const WEIGHTS_NAME: &str = "model.safetensors";
const CONFIG_BYTES: usize = 300;
/// float32 elements in the weights: 2 MiB of data, so a transfer stopped at half is well inside one file.
const WEIGHT_ELEMENTS: usize = 512 * 1024;
/// The tokens the stand-in daemon hands out. Each test has its own, so a search of the shared log finds only its own.
const HAPPY_TOKEN: &str = "hf_job_token_happy_7Qx2";
const SHORT_LIVED_TOKEN: &str = "hf_job_token_short_9Kd4";
const WRONG_TOKEN: &str = "hf_job_token_wrong_3Bv8";
/// A value the daemon hands out for 900 seconds (contracts 8.5), and one shorter than the renew margin.
const LONG_LIFETIME_MS: i64 = 900_000;
const SHORT_LIFETIME_MS: i64 = 30_000;
const HF_LICENSE_FIX: &str = "hf.license.check";
/// The variable that makes this binary a node process for the kill -9 test, naming its test folder (contracts 15.9,
/// tests only), and the one test such a process runs.
const NODE_FOLDER_VARIABLE: &str = "RASTAI_TEST_NODE_FOLDER";
const NODE_PROCESS_TEST: &str = "node_process_for_download_tests";
/// Where a node process writes what it prints, and where it reads the fake Hub's port, in the test folder.
const NODE_OUTPUT_FILE: &str = "node-output.txt";
const HUB_PORT_FILE: &str = "hub-port.txt";
const HF_HUB_OFFLINE: &str = "HF_HUB_OFFLINE";
/// The shared log of this test binary.
const LOG_FILE_NAME: &str = "download_job-node-log.jsonl";
const WAIT_LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
/// How long WatchLive stays quiet before a test takes it that the queue is drained.
const LIVE_QUIET: Duration = Duration::from_millis(500);
const HOUR_SECONDS: u64 = 3600;

// ---- The model the fake Hub serves ----

/// A valid safetensors file with one float32 tensor `weight` of `element_count` elements.
fn tiny_safetensors(element_count: usize, seed: u8) -> Vec<u8> {
    let data = patterned_bytes(element_count * 4, seed);
    let mut header = format!(
        r#"{{"weight":{{"dtype":"F32","shape":[{element_count}],"data_offsets":[0,{}]}}}}"#,
        data.len()
    );
    // The header length is padded to 8 bytes, as the safetensors writers do.
    while header.len() % 8 != 0 {
        header.push(' ');
    }
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&data);
    bytes
}

fn weights_content() -> Vec<u8> {
    tiny_safetensors(WEIGHT_ELEMENTS, 2)
}

fn config_content() -> Vec<u8> {
    patterned_bytes(CONFIG_BYTES, 1)
}

fn total_bytes() -> u64 {
    (weights_content().len() + config_content().len()) as u64
}

fn expected_model_hash() -> String {
    let content = weights_content();
    model_hash(&[&SliceSource { bytes: &content }]).unwrap()
}

fn tiny_repo(gated: Option<GatedAccess>) -> FakeRepo {
    FakeRepo {
        name: MODEL.to_string(),
        commit: COMMIT.to_string(),
        files: vec![
            FakeFile::plain(CONFIG_NAME, config_content()),
            FakeFile::lfs(WEIGHTS_NAME, weights_content()),
        ],
        gated,
    }
}

/// The same repository with its weights file changed by `change`.
fn repo_with_weights(change: impl Fn(&mut FakeFile)) -> FakeRepo {
    let mut repo = tiny_repo(None);
    for file in &mut repo.files {
        if file.name == WEIGHTS_NAME {
            change(file);
        }
    }
    repo
}

fn gated_by(token: &str) -> GatedAccess {
    GatedAccess {
        status: 401,
        granted_token: token.to_string(),
        resolve_only: false,
    }
}

fn half_of_weights() -> usize {
    weights_content().len() / 2
}

// ---- The node ----

/// A node in a test folder, the daemon's side of its link, and a client of its node.sock. The node stops when this
/// is dropped.
struct DownloadNode {
    folder: TestFolder,
    client: NodeServiceClient<Channel>,
    node: tokio::task::JoinHandle<Result<(), rastai_node::error::NodeError>>,
    daemon: common::FakeHub,
}

impl Drop for DownloadNode {
    fn drop(&mut self) {
        self.node.abort();
    }
}

/// The node options of a test folder: the recorded machine without a GPU, the HF cache inside the folder, no
/// free-space margin, and downloads that go to the fake Hub on `hub_port` with no waits between tries.
fn node_options_in(folder: &Path, hub_port: u16) -> NodeOptions {
    let sources = machine_from_fixture(HARDWARE_FIXTURE, folder, NvidiaSmi::Recorded, TOOL_TIMEOUT);
    let mut options = test_node_options(folder, sources);
    options.settings.hf_cache_dir_override = Some(cache_in(folder));
    options.settings.free_space_margin_bytes = 0;
    options.settings.heartbeat_seconds = HOUR_SECONDS;
    options.jobs.downloads = DownloadJobOptions {
        hub: HttpTarget::LoopbackHttp { port: hub_port },
        retry: RetryPolicy {
            limit: DOWNLOAD_RETRY_LIMIT,
            first_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        },
        lock_wait: Duration::ZERO,
        lock_poll: Duration::from_millis(10),
        token_renew_margin: Duration::from_secs(HF_TOKEN_RENEW_MARGIN_SECONDS),
        token_retry_interval: Duration::from_secs(HF_TOKEN_RETRY_SECONDS),
    };
    options
}

fn cache_in(folder: &Path) -> PathBuf {
    folder.join("hf-cache")
}

/// Starts a node on its own task, with a daemon that handshook, so the job can ask it for the token.
async fn start_download_node(hub: &FakeHub, hf_offline: bool) -> DownloadNode {
    start_download_node_with(hub, |options| options.settings.hf_offline = hf_offline).await
}

/// The same, with the test's own change to the node's options.
async fn start_download_node_with(hub: &FakeHub, change: impl FnOnce(&mut NodeOptions)) -> DownloadNode {
    start_shared_log();
    let folder = new_test_folder(TEST_FOLDER_PREFIX);
    let hub_socket = node_hub_socket_path(&test_paths(&folder.path));
    let daemon = start_fake_hub(&hub_socket);
    let mut options = node_options_in(&folder.path, hub.port());
    change(&mut options);
    let (node, mut client) = start_node(options).await;
    let handshake = paired_daemon_handshake(&folder.path, &hub_socket);
    let answer = client.handshake(handshake).await.unwrap().into_inner();
    assert_eq!(answer.diagnostic, None);
    DownloadNode {
        folder,
        client,
        node,
        daemon,
    }
}

/// The node's log, one file for every test of this binary in cargo's folder for test files, read by the tests about
/// the token. The node's own entry starts the logger in the product; a node started by a test doesn't.
fn shared_log_path() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(LOG_FILE_NAME)
}

fn start_shared_log() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        // The last run's lines go first, so a search finds only this run's.
        let _ = fs::remove_file(shared_log_path());
        init_logger(LoggerSettings {
            process_name: "node".to_string(),
            file_path: Some(shared_log_path()),
            level: LogLevel::Debug,
            max_file_bytes: 0,
            keep_files: 0,
        });
    });
}

fn download_spec(run_id: &str, arguments_json: &str) -> JobSpec {
    JobSpec {
        job_id: new_id(IdPrefix::Job).unwrap(),
        run_id: run_id.to_string(),
        kind: JobKind::Download as i32,
        arguments_json: arguments_json.to_string(),
        ..JobSpec::default()
    }
}

fn model_arguments(model_ref: &str) -> String {
    format!(r#"{{"model_ref":"{model_ref}","revision":"{REVISION}"}}"#)
}

fn new_run_id() -> String {
    new_id(IdPrefix::Run).unwrap()
}

async fn list_job(client: &mut NodeServiceClient<Channel>, job_id: &str) -> JobInfo {
    let jobs = client.list_jobs(ListJobsRequest {}).await.unwrap().into_inner().jobs;
    jobs.into_iter()
        .find(|info| info.job_id == job_id)
        .expect("the job is listed")
}

/// Waits until the job has ended and returns its info.
async fn wait_for_end(client: &mut NodeServiceClient<Channel>, job_id: &str) -> JobInfo {
    let started = Instant::now();
    loop {
        let info = list_job(client, job_id).await;
        if is_terminal_job_state(info.state()) {
            return info;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the job didn't end: {info:?}");
        tokio::time::sleep(POLL).await;
    }
}

/// Starts a download of MODEL in a new run and waits for its end.
async fn run_download(node: &mut DownloadNode, arguments_json: &str) -> (JobSpec, JobInfo) {
    let spec = download_spec(&new_run_id(), arguments_json);
    node.client.start_job(spec.clone()).await.unwrap();
    let info = wait_for_end(&mut node.client, &spec.job_id).await;
    (spec, info)
}

/// Every live event of `job_id` the node holds, read through WatchLive until it stays quiet.
async fn live_events_of(client: &mut NodeServiceClient<Channel>, job_id: &str) -> Vec<LiveEvent> {
    let mut stream = client.watch_live(WatchLiveRequest {}).await.unwrap().into_inner();
    let mut events = Vec::new();
    while let Ok(Ok(Some(event))) = tokio::time::timeout(LIVE_QUIET, stream.message()).await {
        if event.job_id == job_id {
            events.push(event);
        }
    }
    events
}

/// The `(bytes_done, bytes_total)` of every `download.progress` among `events`.
fn progress_of(events: &[LiveEvent]) -> Vec<(u64, u64)> {
    let mut progress = Vec::new();
    for event in events {
        if let Some(Payload::DownloadProgress(report)) = &event.payload {
            assert_eq!(report.model_ref, MODEL);
            progress.push((report.bytes_done, report.bytes_total));
        }
    }
    progress
}

/// The job's job.json, as text.
fn job_file_text(folder: &Path, spec: &JobSpec) -> String {
    let run_folder = run_dir(&test_paths(folder), &spec.run_id);
    fs::read_to_string(run_folder.join(JOB_FILE)).unwrap()
}

fn repo_dir_in(folder: &Path) -> PathBuf {
    hf_cache::repo_dir(&cache_in(folder), MODEL)
}

fn weights_blob() -> String {
    sha256_hex(&weights_content())
}

/// Waits until the weights' `.incomplete` file holds `size` bytes.
async fn wait_for_partial_file(folder: &Path, size: usize) -> PathBuf {
    let incomplete = hf_cache::incomplete_path(&repo_dir_in(folder), &weights_blob());
    let started = Instant::now();
    loop {
        let written = fs::metadata(&incomplete).map(|metadata| metadata.len()).unwrap_or(0);
        if written == size as u64 {
            return incomplete;
        }
        assert!(
            started.elapsed() < WAIT_LIMIT,
            "{} holds {written} bytes, not {size}",
            incomplete.display()
        );
        tokio::time::sleep(POLL).await;
    }
}

/// The weights are in the cache whole, and the snapshot names them.
fn assert_weights_in_cache(folder: &Path) {
    let repo_dir = repo_dir_in(folder);
    let blob = hf_cache::blob_path(&repo_dir, &weights_blob());
    assert_eq!(sha256_hex(&fs::read(&blob).unwrap()), weights_blob());
    let snapshot = hf_cache::snapshot_path(&repo_dir, COMMIT, WEIGHTS_NAME);
    assert!(fs::symlink_metadata(&snapshot).unwrap().file_type().is_symlink());
    assert_eq!(fs::canonicalize(&snapshot).unwrap(), fs::canonicalize(&blob).unwrap());
    let incomplete = hf_cache::incomplete_path(&repo_dir, &weights_blob());
    assert!(!incomplete.exists(), "{} is left behind", incomplete.display());
}

/// The secret appears nowhere a person or a file could see it: job.json, the job's info and its Debug print, every
/// live event, and the node's log.
fn assert_secret_hidden(secret: &str, job_file: &str, info: &JobInfo, events: &[LiveEvent]) {
    assert!(!job_file.contains(secret), "job.json holds the token");
    assert!(!format!("{info:?}").contains(secret), "the job's info holds the token");
    for event in events {
        assert!(!format!("{event:?}").contains(secret), "a live event holds the token");
    }
    let log = fs::read_to_string(shared_log_path()).unwrap();
    assert!(!log.is_empty(), "the node wrote no log, so the search proves nothing");
    assert!(!log.contains(secret), "the node's log holds the token");
}

fn secret_answer(value: &str, lifetime_ms: i64, code: Option<(&str, &[(&str, &str)])>) -> SecretAnswer {
    SecretAnswer {
        value: value.to_string(),
        lifetime_ms,
        diagnostic: code.map(|(code, placeholders)| diagnostic_to_proto(&diagnostic(code, placeholders))),
    }
}

fn bearer(token: &str) -> Option<String> {
    Some(format!("Bearer {token}"))
}

// ---- The happy path and the token ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_job_fetches_the_model_and_reports_its_end() {
    let cdn = FakeHub::start(vec![tiny_repo(None)]).await;
    let mut hub_repo = tiny_repo(Some(gated_by(HAPPY_TOKEN)));
    hub_repo.files[1].redirect = Redirect::ToCdn;
    let hub = FakeHub::start_with_cdn(vec![hub_repo], &cdn).await;
    let mut node = start_download_node(&hub, false).await;
    node.daemon
        .answer_get_secret(secret_answer(HAPPY_TOKEN, LONG_LIFETIME_MS, None));

    let (spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;

    assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
    assert_eq!(info.last_error, None);
    assert!(info.started_unix_ms > 0);
    let finished = info.download_finished.clone().expect("download.finished is set");
    assert_eq!(finished.model_ref, MODEL);
    assert_eq!(finished.revision, COMMIT);
    assert!(finished.ok);
    assert_eq!(finished.size_bytes, total_bytes());
    assert_eq!(finished.model_hash, expected_model_hash());
    assert_eq!(finished.diagnostic, None);
    assert!(finished.gated, "the listing named a gating mode");
    assert!(
        finished.fetched_every_file,
        "an empty cache: every byte came in this job"
    );
    assert_weights_in_cache(&node.folder.path);

    // The token went to every Hub request and to no CDN request; a value good for 900 s was asked for once.
    let hub_requests = hub.requests();
    assert!(!hub_requests.is_empty());
    for request in &hub_requests {
        assert_eq!(request.authorization, bearer(HAPPY_TOKEN), "{request:?}");
    }
    let cdn_requests = cdn.file_requests(WEIGHTS_NAME);
    assert_eq!(cdn_requests.len(), 1);
    for request in cdn.requests() {
        assert_eq!(request.authorization, None, "{request:?}");
    }
    let asked = node.daemon.secret_requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].purpose, "hf_download");
    assert_eq!(asked[0].job_id, spec.job_id);

    // download.progress only grows and ends at the total.
    let events = live_events_of(&mut node.client, &spec.job_id).await;
    let progress = progress_of(&events);
    assert!(!progress.is_empty());
    for pair in progress.windows(2) {
        assert!(pair[0].0 <= pair[1].0, "{progress:?}");
    }
    assert_eq!(progress.last(), Some(&(total_bytes(), total_bytes())));

    let job_file = job_file_text(&node.folder.path, &spec);
    assert!(job_file.contains("\"final_state\": \"succeeded\"") || job_file.contains("\"final_state\":\"succeeded\""));
    // The final job.json keeps download.finished as protobuf JSON (M2-19), for a restarted node to list.
    let saved: serde_json::Value = serde_json::from_str(&job_file).unwrap();
    assert_eq!(download_finished_from_json(&saved["download_finished"]), Some(finished));
    assert!(saved.get("last_error").is_none(), "an unset last_error is left out");
    assert_secret_hidden(HAPPY_TOKEN, &job_file, &info, &events);
}

// An empty answer is no token: the download goes on without an Authorization header, and the answer's code is the
// note on download.finished. The same for a refusal of the secret to the job, and for an answer whose value came
// with a code.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_answer_downloads_without_a_token_and_keeps_its_code() {
    let unreadable: &[(&str, &str)] = &[("path", "secrets.enc"), ("reason", "damaged")];
    let refused: &[(&str, &str)] = &[
        ("purpose", "hf_download"),
        ("job_id", "job_x"),
        ("reason", "not allowed"),
    ];
    // The last case carries a value beside its code: an answer with a code is no token, so the value is discarded.
    let cases = [
        ("RRS-S4006", unreadable, ""),
        ("RRS-S4007", refused, ""),
        ("RRS-S4006", unreadable, WRONG_TOKEN),
    ];
    for (code, placeholders, value) in cases {
        let hub = FakeHub::start(vec![tiny_repo(None)]).await;
        let mut node = start_download_node(&hub, false).await;
        node.daemon
            .answer_get_secret(secret_answer(value, LONG_LIFETIME_MS, Some((code, placeholders))));

        let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;

        assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
        let finished = info.download_finished.unwrap();
        assert!(finished.ok);
        assert_eq!(finished.diagnostic.unwrap().code, code);
        for request in hub.requests() {
            assert_eq!(request.authorization, None, "{request:?}");
        }
        assert_eq!(node.daemon.secret_requests().len(), 1, "an empty answer is asked once");
    }
}

// A value that expires within the renew margin is asked for again before the next request, with the product's margin.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_that_expires_within_the_margin_is_asked_for_again() {
    let hub = FakeHub::start(vec![tiny_repo(Some(gated_by(SHORT_LIVED_TOKEN)))]).await;
    let mut node = start_download_node(&hub, false).await;
    node.daemon
        .answer_get_secret(secret_answer(SHORT_LIVED_TOKEN, SHORT_LIFETIME_MS, None));

    let (spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;

    assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
    // The listing and each of the two files asked again.
    let asked = node.daemon.secret_requests().len();
    assert!(asked >= 3, "asked {asked} times");
    assert_eq!(asked, hub.requests().len());
    let events = live_events_of(&mut node.client, &spec.job_id).await;
    let job_file = job_file_text(&node.folder.path, &spec);
    assert_secret_hidden(SHORT_LIVED_TOKEN, &job_file, &info, &events);
}

// A call that gets no answer isn't final: the listing goes without a token, and the next request asks again and
// uses the token it gets.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_secret_call_is_asked_again_and_its_token_used() {
    let mut gate = gated_by(HAPPY_TOKEN);
    gate.resolve_only = true;
    let hub = FakeHub::start(vec![tiny_repo(Some(gate))]).await;
    let mut node = start_download_node_with(&hub, |options| {
        options.jobs.downloads.token_retry_interval = Duration::ZERO
    })
    .await;
    node.daemon
        .answer_get_secret(secret_answer(HAPPY_TOKEN, LONG_LIFETIME_MS, None));
    node.daemon.fail_get_secret_calls(&[0]);

    let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;

    assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
    assert_eq!(node.daemon.secret_requests().len(), 2);
    let requests = hub.requests();
    assert_eq!(
        requests[0].authorization, None,
        "the listing went before the token: {:?}",
        requests[0]
    );
    let files = [hub.file_requests(CONFIG_NAME), hub.file_requests(WEIGHTS_NAME)].concat();
    assert!(!files.is_empty());
    for request in files {
        assert_eq!(request.authorization, bearer(HAPPY_TOKEN), "{request:?}");
    }
}

// A renewal that gets no answer keeps the token the job holds, which hasn't expired: every request still carries it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_renewal_keeps_the_held_token_until_it_expires() {
    let hub = FakeHub::start(vec![tiny_repo(Some(gated_by(SHORT_LIVED_TOKEN)))]).await;
    let mut node = start_download_node_with(&hub, |options| {
        options.jobs.downloads.token_retry_interval = Duration::ZERO
    })
    .await;
    node.daemon
        .answer_get_secret(secret_answer(SHORT_LIVED_TOKEN, SHORT_LIFETIME_MS, None));
    let every_call_after_the_first: Vec<usize> = (1..100).collect();
    node.daemon.fail_get_secret_calls(&every_call_after_the_first);

    let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;

    assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
    let requests = hub.requests();
    for request in &requests {
        assert_eq!(request.authorization, bearer(SHORT_LIVED_TOKEN), "{request:?}");
    }
    // The value expires within the margin, so each request tried to renew it and kept the old one.
    assert_eq!(node.daemon.secret_requests().len(), requests.len());
}

// After a call that got no answer the job doesn't ask again within HF_TOKEN_RETRY_SECONDS: a public download asks once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_secret_call_isnt_repeated_within_the_retry_interval() {
    let hub = FakeHub::start(vec![tiny_repo(None)]).await;
    let mut node = start_download_node(&hub, false).await;
    // No answer is set, so every call fails.
    let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;
    assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
    assert!(hub.requests().len() >= 3);
    assert_eq!(node.daemon.secret_requests().len(), 1);
}

// ---- Refusals ----

// A gated repository with no token (the daemon can't be asked) or one without access fails with RRS-N3005 and its fix.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gated_model_without_access_fails_with_n3005_and_its_fix() {
    for answer in [None, Some(secret_answer(WRONG_TOKEN, LONG_LIFETIME_MS, None))] {
        let hub = FakeHub::start(vec![tiny_repo(Some(gated_by(HAPPY_TOKEN)))]).await;
        let mut node = start_download_node(&hub, false).await;
        if let Some(answer) = answer {
            node.daemon.answer_get_secret(answer);
        }

        let (spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;

        assert_eq!(info.state(), JobState::Failed, "{info:?}");
        let error = info.last_error.clone().unwrap();
        assert_eq!(error.code, "RRS-N3005");
        assert_eq!(error.fix_command_id, HF_LICENSE_FIX);
        let finished = info.download_finished.clone().unwrap();
        assert!(!finished.ok);
        assert_eq!(finished.revision, REVISION);
        assert_eq!(finished.diagnostic.unwrap().code, "RRS-N3005");
        let events = live_events_of(&mut node.client, &spec.job_id).await;
        let job_file = job_file_text(&node.folder.path, &spec);
        assert_secret_hidden(WRONG_TOKEN, &job_file, &info, &events);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_repository_fails_with_n3004() {
    let hub = FakeHub::start(vec![tiny_repo(None)]).await;
    let mut node = start_download_node(&hub, false).await;
    let (_spec, info) = run_download(&mut node, &model_arguments(MISSING_MODEL)).await;
    assert_eq!(info.state(), JobState::Failed, "{info:?}");
    assert_eq!(info.last_error.unwrap().code, "RRS-N3004");
    let finished = info.download_finished.unwrap();
    assert_eq!(finished.model_ref, MISSING_MODEL);
    assert!(!finished.ok);
    assert!(finished.model_hash.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_doesnt_match_its_hash_fails_with_n3003() {
    let repo = repo_with_weights(|file| file.listed_sha256 = Some(sha256_hex(b"other bytes")));
    let hub = FakeHub::start(vec![repo]).await;
    let mut node = start_download_node(&hub, false).await;
    let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;
    assert_eq!(info.state(), JobState::Failed, "{info:?}");
    assert_eq!(info.last_error.unwrap().code, "RRS-N3003");
    assert!(!info.download_finished.unwrap().ok);
}

// A redirect the client can't follow is refused at once: one request, no retry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redirect_without_a_target_fails_with_n3013_and_isnt_retried() {
    let repo = repo_with_weights(|file| file.redirect = Redirect::NoLocation);
    let hub = FakeHub::start(vec![repo]).await;
    let mut node = start_download_node(&hub, false).await;
    let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;
    assert_eq!(info.state(), JobState::Failed, "{info:?}");
    assert_eq!(info.last_error.unwrap().code, "RRS-N3013");
    assert_eq!(hub.file_requests(WEIGHTS_NAME).len(), 1);
}

// The hf.offline setting refuses the download before any request, and the token is never asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_offline_setting_refuses_with_n3006_and_no_request() {
    let hub = FakeHub::start(vec![tiny_repo(None)]).await;
    let mut node = start_download_node(&hub, true).await;
    let (_spec, info) = run_download(&mut node, &model_arguments(MODEL)).await;
    assert_eq!(info.state(), JobState::Failed, "{info:?}");
    assert_eq!(info.last_error.unwrap().code, "RRS-N3006");
    assert!(hub.requests().is_empty(), "{:?}", hub.requests());
    assert!(node.daemon.secret_requests().is_empty());
}

// Arguments that aren't model.download arguments fail the start with RRS-J2001; a file by url isn't built yet
// (RRS-N0004). Neither job reached the transfer, so neither has a download.finished, and each gives its run back:
// both are in one run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn arguments_the_node_cant_download_fail_the_start() {
    let hub = FakeHub::start(vec![tiny_repo(None)]).await;
    let mut node = start_download_node(&hub, false).await;
    let run_id = new_run_id();
    let by_url = r#"{"model_ref":"acme/tiny-model","files":[{"name":"x.json","url":"https://example.com/x","hash":"blake3:00"}]}"#;
    for (arguments, code) in [("{}", "RRS-J2001"), (by_url, "RRS-N0004")] {
        let spec = download_spec(&run_id, arguments);
        let started = node.client.start_job(spec).await.unwrap().into_inner();
        assert_eq!(started.state(), JobState::Failed, "{started:?}");
        assert_eq!(started.last_error.unwrap().code, code);
        assert_eq!(started.download_finished, None);
    }
    assert!(hub.requests().is_empty());
    assert!(!run_dir(&test_paths(&node.folder.path), &run_id).exists());
}

// ---- Signals ----

// CANCEL stops the transfer mid-file at once: the job is cancelled, its download.finished says not ok with no
// diagnostic, and the .incomplete file stays for a later job. Signals a download doesn't take are RRS-J0004.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_stops_the_transfer_and_keeps_the_partial_file() {
    let half = half_of_weights();
    let repo = repo_with_weights(|file| {
        file.drop_after = Some(half);
        file.stalls_at_drop = true;
    });
    let hub = FakeHub::start(vec![repo]).await;
    let mut node = start_download_node(&hub, false).await;
    let spec = download_spec(&new_run_id(), &model_arguments(MODEL));
    node.client.start_job(spec.clone()).await.unwrap();
    let incomplete = wait_for_partial_file(&node.folder.path, half).await;

    let paused = signal(&mut node.client, &spec.job_id, JobSignal::Pause).await;
    assert_eq!(paused.unwrap().code, "RRS-J0004");
    let cancelled = signal(&mut node.client, &spec.job_id, JobSignal::Cancel).await;
    assert_eq!(cancelled, None);
    let info = wait_for_end(&mut node.client, &spec.job_id).await;

    assert_eq!(info.state(), JobState::Cancelled, "{info:?}");
    assert_eq!(info.last_error, None);
    let finished = info.download_finished.unwrap();
    assert!(!finished.ok);
    assert_eq!(finished.diagnostic, None);
    assert_eq!(fs::metadata(&incomplete).unwrap().len(), half as u64);
    assert!(!hf_cache::blob_path(&repo_dir_in(&node.folder.path), &weights_blob()).exists());
    assert_eq!(hub.file_requests(WEIGHTS_NAME).len(), 1);
    let again = signal(&mut node.client, &spec.job_id, JobSignal::Kill).await;
    assert_eq!(again.unwrap().code, "RRS-J0004");
}

async fn signal(
    client: &mut NodeServiceClient<Channel>,
    job_id: &str,
    signal: JobSignal,
) -> Option<rastai_proto::common::v1::Diagnostic> {
    let request = SignalJobRequest {
        job_id: job_id.to_string(),
        signal: signal as i32,
    };
    client.signal_job(request).await.unwrap().into_inner().diagnostic
}

// ---- The node as a process of its own ----

/// Not a test of its own: the process tests start this binary again to run only this, with
/// `RASTAI_TEST_NODE_FOLDER` naming the folder, so the node is a process they can SIGKILL or give an environment.
/// Without the variable it returns at once.
#[test]
fn node_process_for_download_tests() {
    let Ok(folder) = std::env::var(NODE_FOLDER_VARIABLE) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let hub_port: u16 = fs::read_to_string(folder.join(HUB_PORT_FILE))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let stopped = runtime.block_on(run_node(node_options_in(&folder, hub_port)));
    panic!("the node stopped: {stopped:?}");
}

/// A node process and a client of its node.sock. It is SIGKILLed when dropped.
struct NodeProcess {
    process: Child,
    client: NodeServiceClient<Channel>,
}

impl Drop for NodeProcess {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl NodeProcess {
    /// kill -9, then waits until the process is gone.
    fn kill_9(mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

/// Starts a node process in `folder`, downloading from the fake Hub on `hub_port`, with `environment` added to its
/// own, and returns once its node.sock answers.
async fn start_node_process(folder: &Path, hub_port: u16, environment: &[(&str, &str)]) -> NodeProcess {
    fs::write(folder.join(HUB_PORT_FILE), hub_port.to_string()).unwrap();
    let output = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(NODE_OUTPUT_FILE))
        .unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([NODE_PROCESS_TEST, "--exact", "--nocapture"])
        .env(NODE_FOLDER_VARIABLE, folder)
        .env_remove(HF_HUB_OFFLINE)
        .stdin(Stdio::null())
        .stdout(output.try_clone().unwrap())
        .stderr(output);
    for (name, value) in environment {
        command.env(name, value);
    }
    let mut process = command.spawn().unwrap();
    let socket_path = node_socket_path(&test_paths(folder));
    let started = Instant::now();
    loop {
        if let Ok(channel) = connect_grpc_channel(&socket_path).await {
            return NodeProcess {
                process,
                client: NodeServiceClient::new(channel),
            };
        }
        let exited = process.try_wait().unwrap();
        let output = fs::read_to_string(folder.join(NODE_OUTPUT_FILE)).unwrap_or_default();
        if exited.is_some() || started.elapsed() >= WAIT_LIMIT {
            let _ = process.kill();
            let _ = process.wait();
        }
        assert!(exited.is_none(), "the node process stopped: {exited:?}\n{output}");
        assert!(started.elapsed() < WAIT_LIMIT, "node.sock didn't answer\n{output}");
        tokio::time::sleep(POLL).await;
    }
}

/// A new test folder with the recorded machine in it, for a node process.
fn node_process_folder() -> TestFolder {
    let folder = new_test_folder(TEST_FOLDER_PREFIX);
    // The machine's files are laid out once here; the node process lays them out again over the same files.
    machine_from_fixture(HARDWARE_FIXTURE, &folder.path, NvidiaSmi::Recorded, TOOL_TIMEOUT);
    folder
}

// HF_HUB_OFFLINE=1 in the node's own environment refuses the download: the fake Hub sees no request at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hf_hub_offline_in_the_nodes_environment_refuses_with_no_request() {
    let hub = FakeHub::start(vec![tiny_repo(None)]).await;
    let folder = node_process_folder();
    let mut node = start_node_process(&folder.path, hub.port(), &[(HF_HUB_OFFLINE, "1")]).await;
    let spec = download_spec(&new_run_id(), &model_arguments(MODEL));
    node.client.start_job(spec.clone()).await.unwrap();
    let info = wait_for_end(&mut node.client, &spec.job_id).await;
    assert_eq!(info.state(), JobState::Failed, "{info:?}");
    assert_eq!(info.last_error.unwrap().code, "RRS-N3006");
    assert!(hub.requests().is_empty(), "{:?}", hub.requests());
}

// The crash row: kill -9 of the node while the weights are half fetched. After the restart the old job is failed
// with RRS-J3007 and has no download.finished; the same download submitted again asks only for the rest of the file
// (a Range from the .incomplete size), and the finished file matches its SHA-256 with the snapshot link in place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_resumes_from_the_partial_file_after_kill_9_of_the_node() {
    let half = half_of_weights();
    let repo = repo_with_weights(|file| {
        file.drop_after = Some(half);
        file.stalls_at_drop = true;
    });
    let hub = FakeHub::start(vec![repo]).await;
    let folder = node_process_folder();
    let run_id = new_run_id();
    let arguments = model_arguments(MODEL);

    let mut first_node = start_node_process(&folder.path, hub.port(), &[]).await;
    let first = download_spec(&run_id, &arguments);
    first_node.client.start_job(first.clone()).await.unwrap();
    wait_for_partial_file(&folder.path, half).await;
    first_node.kill_9();

    let mut node = start_node_process(&folder.path, hub.port(), &[]).await;
    let lost = list_job(&mut node.client, &first.job_id).await;
    assert_eq!(lost.state(), JobState::Failed, "{lost:?}");
    assert_eq!(lost.last_error.unwrap().code, "RRS-J3007");
    assert_eq!(lost.download_finished, None);

    let again = download_spec(&run_id, &arguments);
    let started = node.client.start_job(again.clone()).await.unwrap().into_inner();
    assert_eq!(started.last_error, None, "{started:?}");
    let info = wait_for_end(&mut node.client, &again.job_id).await;

    assert_eq!(info.state(), JobState::Succeeded, "{info:?}");
    let finished = info.download_finished.unwrap();
    assert_eq!(finished.model_hash, expected_model_hash());
    assert_eq!(finished.size_bytes, total_bytes());
    assert!(
        !finished.fetched_every_file,
        "the weights resumed from the killed job's partial file (M2-19)"
    );
    let weights_requests = hub.file_requests(WEIGHTS_NAME);
    assert_eq!(weights_requests.len(), 2, "{weights_requests:?}");
    assert_eq!(weights_requests[0].range, None);
    assert_eq!(weights_requests[1].range, Some(format!("bytes={half}-")));
    assert_weights_in_cache(&folder.path);
}

// M2-19: a download that ended before the node restarted is listed after the restart as what it was, from its final
// job.json: a success with its download.finished, a failure with its last_error. Neither is run or signalled again.
// A job the restart ended with RRS-J3007 is saved the same way and listed so after a later restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_that_ended_before_a_restart_is_listed_with_its_end() {
    let half = half_of_weights();
    let hub = FakeHub::start(vec![tiny_repo(None)]).await;
    let folder = node_process_folder();

    let mut first_node = start_node_process(&folder.path, hub.port(), &[]).await;
    let succeeded = download_spec(&new_run_id(), &model_arguments(MODEL));
    first_node.client.start_job(succeeded.clone()).await.unwrap();
    let succeeded_info = wait_for_end(&mut first_node.client, &succeeded.job_id).await;
    assert_eq!(succeeded_info.state(), JobState::Succeeded, "{succeeded_info:?}");
    let failed = download_spec(&new_run_id(), &model_arguments(MISSING_MODEL));
    first_node.client.start_job(failed.clone()).await.unwrap();
    let failed_info = wait_for_end(&mut first_node.client, &failed.job_id).await;
    assert_eq!(failed_info.last_error.as_ref().unwrap().code, "RRS-N3004");
    first_node.kill_9();

    let mut second_node = start_node_process(&folder.path, hub.port(), &[]).await;
    assert_eq!(
        list_job(&mut second_node.client, &succeeded.job_id).await,
        succeeded_info
    );
    assert_eq!(list_job(&mut second_node.client, &failed.job_id).await, failed_info);
    let requests_before = hub.requests().len();
    let refused = signal(&mut second_node.client, &succeeded.job_id, JobSignal::Cancel).await;
    assert!(refused.is_some(), "an ended job takes no signal");

    // A job lost with the second node: ended RRS-J3007 by the third, and listed so by the fourth.
    let lost_hub = FakeHub::start(vec![repo_with_weights(|file| {
        file.drop_after = Some(half);
        file.stalls_at_drop = true;
    })])
    .await;
    drop(second_node);
    let mut third_node = start_node_process(&folder.path, lost_hub.port(), &[]).await;
    let lost = download_spec(&new_run_id(), &model_arguments(MODEL));
    let cache_repo = repo_dir_in(&folder.path);
    let _ = fs::remove_dir_all(&cache_repo);
    third_node.client.start_job(lost.clone()).await.unwrap();
    wait_for_partial_file(&folder.path, half).await;
    third_node.kill_9();
    let mut fourth_node = start_node_process(&folder.path, lost_hub.port(), &[]).await;
    let lost_info = list_job(&mut fourth_node.client, &lost.job_id).await;
    assert_eq!(lost_info.last_error.as_ref().unwrap().code, "RRS-J3007");
    drop(fourth_node);
    let mut fifth_node = start_node_process(&folder.path, lost_hub.port(), &[]).await;
    assert_eq!(list_job(&mut fifth_node.client, &lost.job_id).await, lost_info);
    assert_eq!(
        list_job(&mut fifth_node.client, &succeeded.job_id).await,
        succeeded_info
    );
    assert_eq!(hub.requests().len(), requests_before, "nothing ran again");
}
