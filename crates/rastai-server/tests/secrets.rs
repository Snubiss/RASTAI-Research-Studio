//! The secret stores and the Hugging Face sign-in (M2-18; contracts 8.5, platform flow 1.4, issue #74): `secret.*`
//! against a fake keychain, the read-through order and its codes, `secrets.enc` and `secrets.key` on disk, `hf.login`
//! and `hf.license.check` against the fake Hub of fixtures/hf-server (never the network), the egress report of a Hub
//! call, and `NodeHubService.GetSecret`. Each test starts a daemon on its own temporary folders.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;
#[allow(dead_code)]
#[path = "../../../fixtures/hf-server/fake_hub.rs"]
mod fake_hub;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

use rastai_core::paths::{DataPaths, encrypted_secrets_path, node_hub_socket_path, rastai_db_path, secrets_key_path};
use rastai_core::principal::owner_principal;
use rastai_core::time::now_unix_ms;
use rastai_diag::diagnostic::Diagnostic;
use rastai_node::error::CODE_HUB_API_REDIRECT;
use rastai_node::handshake::request_with_session_token;
use rastai_node::hf_account::{HF_API_EGRESS_PURPOSE, HUB_ANSWER_LIMIT_BYTES};
use rastai_proto::commands::v1::ExecuteResponse;
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::node::v1::node_hub_service_client::NodeHubServiceClient;
use rastai_proto::node::v1::{GetSecretRequest, JobKind, JobSpec};
use rastai_server::daemon::RunningDaemon;
use rastai_server::error::server_error_diagnostic;
use rastai_server::events::bus::subscribe;
use rastai_server::keychain::{Keychain, KeychainFailure};
use rastai_server::nodes::node_hub::{GET_SECRET_LIFETIME_SECONDS, answer_get_secret};
use rastai_server::scheduler::downloads::write_download_spec;
use rastai_server::scheduler::launch::launch_job;
use rastai_server::scheduler::queue::{job_is_in_launch, mark_job_in_launch, set_job_in_launch};
use rastai_server::secrets::{
    SECRET_NAME_LIMIT_BYTES, SECRET_VALUE_LIMIT_BYTES, get_optional_secret, get_secret, list_secrets, replace_keychain,
};
use rastai_store::index::journal::get_journal;
use rastai_store::index::reads::{list_table_columns, list_table_rows, open_index_reader};
use rastai_store::index::runs::{JobRow, RunRow, get_job};
use rastai_store::index::writes::IndexWrite;
use rastai_store::writer_thread::write_index;
use rastai_transport::grpc_channel::connect_grpc_channel;
use rastai_transport::http_client::HttpTarget;
use serde_json::{Value, json};

use common::{
    execute_request, ok_result, remove_test_folder, response_codes, run_command, start_quiet_test_daemon,
    start_test_daemon, stop_test_daemon, test_paths,
};
use fake_hub::{FakeFile, FakeHub, FakeRepo, GatedAccess, Redirect};

/// Values no output may ever show. Each is unusual enough that finding it anywhere means it leaked.
const SECRET_VALUE: &str = "sv_test_value_7Qx2mZ_never_shown";
const HF_TOKEN: &str = "hf_test_token_9Kp4wR_never_shown";
const OTHER_TOKEN: &str = "hf_test_token_without_access_3Jd8";
const HF_USER: &str = "test-user";
const REDACTED: &str = "<redacted>";
const OPEN_REPO: &str = "acme/open-model";
const GATED_REPO: &str = "acme/gated-model";
const LICENSE_LINK: &str = "https://example.invalid/gated-model/terms";
const RUN_ID: &str = "run_01JA2B3C4D5E6F7G8H9J0K1M2N";
const JOB_ID: &str = "job_01JA2B3C4D5E6F7G8H9J0K1M2N";
/// How long a listing may take with a FIFO in place of a file before the test calls it a hang.
const FIFO_WAIT_SECONDS: u64 = 10;
const UNKNOWN_JOB_ID: &str = "job_01JB2B3C4D5E6F7G8H9J0K1M2N";
const ELSEWHERE_NODE_ID: &str = "node_elsewhere";

// ---- The fake keychain ----

/// How the fake keychain answers, in contracts 8.5's four ways: with a value or absent, with a refusal, not answering
/// (a service that exists and fails), or unavailable (no keychain service on this machine).
#[derive(Clone, Copy, PartialEq, Eq)]
enum FakeMode {
    Answers,
    Refuses,
    NotAnswering,
    Unavailable,
}

/// A keychain in memory, switchable between the three answers a real one gives.
struct FakeKeychain {
    entries: Mutex<BTreeMap<String, String>>,
    mode: Mutex<FakeMode>,
}

impl FakeKeychain {
    fn failure(&self) -> Option<KeychainFailure> {
        match *self.mode.lock().unwrap() {
            FakeMode::Answers => None,
            FakeMode::Refuses => Some(KeychainFailure::Locked),
            FakeMode::NotAnswering => Some(KeychainFailure::NotAnswering),
            FakeMode::Unavailable => Some(KeychainFailure::NoService),
        }
    }

    fn set_mode(&self, mode: FakeMode) {
        *self.mode.lock().unwrap() = mode;
    }

    fn holds(&self, name: &str) -> bool {
        self.entries.lock().unwrap().contains_key(name)
    }
}

impl Keychain for FakeKeychain {
    fn read(&self, name: &str) -> Result<Option<String>, KeychainFailure> {
        match self.failure() {
            Some(failure) => Err(failure),
            None => Ok(self.entries.lock().unwrap().get(name).cloned()),
        }
    }

    fn write(&self, name: &str, value: &str) -> Result<(), KeychainFailure> {
        match self.failure() {
            Some(failure) => Err(failure),
            None => {
                self.entries.lock().unwrap().insert(name.to_string(), value.to_string());
                Ok(())
            }
        }
    }

    fn remove(&self, name: &str) -> Result<bool, KeychainFailure> {
        match self.failure() {
            Some(failure) => Err(failure),
            None => Ok(self.entries.lock().unwrap().remove(name).is_some()),
        }
    }
}

/// Puts a fake keychain in the daemon, answering as `mode`.
fn install_fake_keychain(running: &RunningDaemon, mode: FakeMode) -> Arc<FakeKeychain> {
    let keychain = Arc::new(FakeKeychain {
        entries: Mutex::new(BTreeMap::new()),
        mode: Mutex::new(mode),
    });
    replace_keychain(&running.server.secrets, keychain.clone());
    keychain
}

// ---- Helpers ----

async fn run(running: &RunningDaemon, command_id: &str, arguments: Value) -> ExecuteResponse {
    let request = execute_request(command_id, &arguments.to_string());
    run_command(&running.server, &owner_principal(), request).await
}

async fn set(running: &RunningDaemon, name: &str, value: &str) -> ExecuteResponse {
    run(running, "secret.set", json!({"name": name, "value": value})).await
}

fn warning_codes(response: &ExecuteResponse) -> Vec<String> {
    response
        .diagnostics
        .iter()
        .map(|warning| warning.code.clone())
        .collect()
}

fn listed(response: &ExecuteResponse) -> Vec<(String, String)> {
    let result = ok_result(response);
    let rows = result["secrets"].as_array().unwrap();
    rows.iter()
        .map(|row| {
            let name = row["name"].as_str().unwrap().to_string();
            (name, row["store"].as_str().unwrap().to_string())
        })
        .collect()
}

fn row(name: &str, store: &str) -> (String, String) {
    (name.to_string(), store.to_string())
}

/// The journal row of one run, as its Debug text.
fn journal_text(running: &RunningDaemon, journal_id: &str) -> String {
    let reader = open_index_reader(&running.server.store.index_readers).unwrap();
    format!("{:?}", get_journal(&reader, journal_id).unwrap().unwrap())
}

fn stored_value(running: &RunningDaemon, name: &str) -> Option<String> {
    get_secret(&running.server.secrets, &running.server.paths, name).unwrap()
}

/// Every row of every table of rastai.db and the bytes of its files, as text: where a leaked value would sit.
fn everything_stored(running: &RunningDaemon, paths: &DataPaths) -> String {
    let reader = open_index_reader(&running.server.store.index_readers).unwrap();
    let mut text = String::new();
    for table in list_table_columns(&reader).unwrap() {
        for table_row in list_table_rows(&reader, &table.table_name).unwrap() {
            text.push_str(&table_row.join("\t"));
            text.push('\n');
        }
    }
    let database = rastai_db_path(paths);
    for file in [database.clone(), database.with_extension("db-wal")] {
        text.push_str(&String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()));
    }
    text
}

/// Every file under the state folder (the daemon's log) as text.
fn everything_logged(paths: &DataPaths) -> String {
    let mut text = String::new();
    let mut folders = vec![paths.state.clone()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                text.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default()));
            }
        }
    }
    text
}

fn mode_of(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn tmp_beside(path: &std::path::Path) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

// ---- secret.* against the fake keychain ----

// Acceptance (#74): set, list (names only) and delete against a fake keychain.
#[tokio::test(flavor = "multi_thread")]
async fn set_list_and_delete_go_to_the_keychain_and_list_names_only() {
    let paths = test_paths("sec-keychain");
    let running = start_test_daemon(&paths).await;
    let keychain = install_fake_keychain(&running, FakeMode::Answers);
    let written = set(&running, "hf_token", SECRET_VALUE).await;
    assert!(written.ok, "{:?}", written.diagnostics);
    assert!(written.diagnostics.is_empty());
    assert!(keychain.holds("hf_token"));
    assert!(
        !encrypted_secrets_path(&paths).exists(),
        "a working keychain leaves the file alone"
    );
    let listing = run(&running, "secret.list", json!({})).await;
    assert_eq!(listed(&listing), [row("hf_token", "keychain")]);
    assert!(!listing.result_json.contains(SECRET_VALUE));
    let deleted = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(ok_result(&deleted), json!({"name": "hf_token", "removed": true}));
    assert!(!keychain.holds("hf_token"));
    assert!(listed(&run(&running, "secret.list", json!({})).await).is_empty());
    let again = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(ok_result(&again)["removed"], json!(false));
    // The journal holds the value redacted, and nothing the daemon stored holds it at all.
    assert!(journal_text(&running, &written.journal_id).contains(REDACTED));
    assert!(!everything_stored(&running, &paths).contains(SECRET_VALUE));
    stop_test_daemon(running).await;
    assert!(!everything_logged(&paths).contains(SECRET_VALUE));
    remove_test_folder(&paths);
}

// Decision 2 of 2026-10-15: a secret saved while the keychain was down is still found once it is back, and the list
// shows each store, the keychain's row first. Decision 5 of 2026-12-17: a write that lands in the keychain takes the
// name out of the file, so one store holds it.
#[tokio::test(flavor = "multi_thread")]
async fn lookups_read_through_and_a_keychain_write_leaves_the_file() {
    let paths = test_paths("sec-read-through");
    let running = start_test_daemon(&paths).await;
    let keychain = install_fake_keychain(&running, FakeMode::NotAnswering);
    let written = set(&running, "hf_token", SECRET_VALUE).await;
    assert!(written.ok, "{:?}", written.diagnostics);
    assert!(encrypted_secrets_path(&paths).exists());
    keychain.set_mode(FakeMode::Answers);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    assert_eq!(
        listed(&run(&running, "secret.list", json!({})).await),
        [row("hf_token", "encrypted_file")]
    );
    // The keychain is back: the next write lands there and the file's copy goes.
    let landed = set(&running, "hf_token", "newer-value").await;
    assert!(landed.ok && landed.diagnostics.is_empty(), "{:?}", landed.diagnostics);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some("newer-value"));
    assert_eq!(
        listed(&run(&running, "secret.list", json!({})).await),
        [row("hf_token", "keychain")]
    );
    keychain.set_mode(FakeMode::NotAnswering);
    let left = get_optional_secret(&running.server.secrets, &paths, "hf_token").unwrap();
    assert_eq!(left.value, None, "no older copy is left in the file");
    // Both stores hold a name only when the keychain went away after it was written there; the keychain's row is first.
    assert!(set(&running, "hf_token", "while-down").await.ok);
    keychain.set_mode(FakeMode::Answers);
    let both = listed(&run(&running, "secret.list", json!({})).await);
    assert_eq!(both, [row("hf_token", "keychain"), row("hf_token", "encrypted_file")]);
    // A delete removes it from both stores.
    assert!(run(&running, "secret.delete", json!({"name": "hf_token"})).await.ok);
    assert_eq!(stored_value(&running, "hf_token"), None);
    assert!(listed(&run(&running, "secret.list", json!({})).await).is_empty());
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Acceptance (#74): the fallback warns once with RRS-S4001. Contracts 8.5 and 10.3 settle "once": every write that
// goes to the file carries exactly one, and a write the keychain takes carries none.
#[tokio::test(flavor = "multi_thread")]
async fn every_write_to_the_file_warns_once_with_s4001() {
    let paths = test_paths("sec-warn-once");
    let running = start_test_daemon(&paths).await;
    install_fake_keychain(&running, FakeMode::NotAnswering);
    let first = set(&running, "hf_token", SECRET_VALUE).await;
    assert!(first.ok, "{:?}", first.diagnostics);
    assert_eq!(warning_codes(&first), ["RRS-S4001"]);
    let message = &first.diagnostics[0].message;
    assert!(message.contains("(not_answering)"), "{message}");
    let second = set(&running, "archive.mysql", SECRET_VALUE).await;
    assert!(second.ok, "{:?}", second.diagnostics);
    assert_eq!(warning_codes(&second), ["RRS-S4001"]);
    // Contracts 8.5: the listing says only the file was checked while the keychain isn't answering.
    let listing = run(&running, "secret.list", json!({})).await;
    assert_eq!(warning_codes(&listing), ["RRS-S4008"]);
    let rows = listed(&listing);
    assert_eq!(
        rows,
        [
            row("archive.mysql", "encrypted_file"),
            row("hf_token", "encrypted_file")
        ]
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The production keychain of this version (none, issue #322): every secret goes to the file, each write's warning says
// so plainly, and a name the file lacks is missing, not "the keychain may hold it".
#[tokio::test(flavor = "multi_thread")]
async fn without_a_keychain_the_file_holds_everything_and_says_why() {
    let paths = test_paths("sec-no-keychain");
    let running = start_test_daemon(&paths).await;
    let listing = run(&running, "secret.list", json!({})).await;
    assert!(
        listing.ok && listing.diagnostics.is_empty(),
        "{:?}",
        listing.diagnostics
    );
    let written = set(&running, "hf_token", SECRET_VALUE).await;
    assert_eq!(warning_codes(&written), ["RRS-S4001"]);
    assert!(written.diagnostics[0].message.contains("(not_wired_in)"));
    let again = set(&running, "archive.objects", SECRET_VALUE).await;
    assert!(again.ok, "{:?}", again.diagnostics);
    assert_eq!(warning_codes(&again), ["RRS-S4001"]);
    assert_eq!(
        listed(&run(&running, "secret.list", json!({})).await),
        [
            row("archive.objects", "encrypted_file"),
            row("hf_token", "encrypted_file")
        ]
    );
    assert_eq!(stored_value(&running, "archive.mysql"), None);
    let missing = run(&running, "secret.delete", json!({"name": "archive.mysql"})).await;
    assert_eq!(ok_result(&missing)["removed"], json!(false));
    assert!(
        missing.diagnostics.is_empty(),
        "nothing to check: {:?}",
        missing.diagnostics
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Decision 2 of 2026-12-17: with this version's keychain (none), no normal path is RRS-S4004 or says to unlock a
// keychain: the first run with no token, an empty listing, a public model's check, a gated one's without a token.
#[tokio::test(flavor = "multi_thread")]
async fn a_first_run_without_a_keychain_never_asks_for_one() {
    let paths = test_paths("sec-first-run");
    let (running, _hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    let open = run(&running, "hf.license.check", json!({"repo_id": OPEN_REPO})).await;
    assert_eq!(ok_result(&open)["accepted"], json!(true));
    let gated = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    assert_eq!(response_codes(&gated), ["RRS-N3007"]);
    let listing = run(&running, "secret.list", json!({})).await;
    assert!(listed(&listing).is_empty());
    let deleted = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert!(deleted.ok);
    for response in [open, gated, listing, deleted] {
        let codes = response_codes(&response);
        assert!(
            !codes.contains(&"RRS-S4004".to_string()) && !codes.contains(&"RRS-S4008".to_string()),
            "{response:?}"
        );
        for shown in &response.diagnostics {
            assert!(
                !shown.message.contains("unlock") && !shown.message.contains("Unlock"),
                "{}",
                shown.message
            );
        }
    }
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Decision 3 of 2026-10-14: a keychain that refuses a read is S4002 and the file's copy isn't used; one that refuses
// a delete is S4003 and nothing is removed; one that refuses a write keeps S3005.
#[tokio::test(flavor = "multi_thread")]
async fn a_keychain_that_says_no_stops_the_call_with_its_own_code() {
    let paths = test_paths("sec-refused");
    let running = start_test_daemon(&paths).await;
    let keychain = install_fake_keychain(&running, FakeMode::Answers);
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    keychain.set_mode(FakeMode::NotAnswering);
    assert!(set(&running, "hf_token", "file-copy").await.ok);
    keychain.set_mode(FakeMode::Refuses);
    let read = get_secret(&running.server.secrets, &paths, "hf_token").unwrap_err();
    assert_eq!(read.code(), "RRS-S4002");
    let listing = run(&running, "secret.list", json!({})).await;
    assert_eq!(response_codes(&listing), ["RRS-S4002"]);
    let deleted = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(response_codes(&deleted), ["RRS-S4003"]);
    let written = set(&running, "other", SECRET_VALUE).await;
    assert_eq!(response_codes(&written), ["RRS-S3005"]);
    assert!(written.diagnostics[0].message.contains("locked"));
    keychain.set_mode(FakeMode::Answers);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    let both = listed(&run(&running, "secret.list", json!({})).await);
    assert_eq!(
        both,
        [row("hf_token", "keychain"), row("hf_token", "encrypted_file")],
        "nothing was removed"
    );
    for response in [listing, deleted, written] {
        assert!(!format!("{response:?}").contains(SECRET_VALUE));
    }
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Decision 2 of 2026-12-17: a keychain service that doesn't answer, while the file lacks the name, is RRS-S4004 only
// for a caller that needs the value (a gated model's check); one that can go on without it (a public model's check,
// GetSecret) treats it as absent. Decision of the same day on the delete: it removes the file's copy, succeeds, and
// warns that the keychain wasn't checked.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_keychain_fails_only_a_caller_that_needs_the_value() {
    let paths = test_paths("sec-silent");
    let (running, _hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    install_fake_keychain(&running, FakeMode::NotAnswering);
    let read = get_secret(&running.server.secrets, &paths, "hf_token").unwrap_err();
    assert_eq!(read.code(), "RRS-S4004");
    let shown = rastai_server::error::server_error_diagnostic(&read);
    assert!(
        shown.message.contains("hf_token") && !shown.message.contains("not_answering"),
        "{}",
        shown.message
    );
    let optional = get_optional_secret(&running.server.secrets, &paths, "hf_token").unwrap();
    assert_eq!((optional.value, optional.warning), (None, None));
    let open = run(&running, "hf.license.check", json!({"repo_id": OPEN_REPO})).await;
    assert_eq!(ok_result(&open)["accepted"], json!(true));
    let gated = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    assert_eq!(
        response_codes(&gated),
        ["RRS-S4004"],
        "not RRS-N3007: the token may be in the keychain"
    );
    insert_job(&running, ELSEWHERE_NODE_ID, "download", "running").await;
    let answer = answer_get_secret(&running.server, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert!(
        answer.value.is_empty() && answer.diagnostic.is_none(),
        "a public download goes on"
    );
    let nothing = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(ok_result(&nothing)["removed"], json!(false));
    assert_eq!(warning_codes(&nothing), ["RRS-S4008"]);
    let message = &nothing.diagnostics[0].message;
    // Contracts 8.5 (round 3): RRS-S4008 names the command and has no `{reason}`.
    assert!(
        message.contains("secret.delete") && !message.contains("not_answering"),
        "{message}"
    );
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    let listing = run(&running, "secret.list", json!({})).await;
    assert_eq!(listed(&listing), [row("hf_token", "encrypted_file")]);
    assert_eq!(warning_codes(&listing), ["RRS-S4008"]);
    assert!(listing.diagnostics[0].message.contains("secret.list"));
    let deleted = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(ok_result(&deleted)["removed"], json!(true));
    assert_eq!(warning_codes(&deleted), ["RRS-S4008"]);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 8.5: a keychain that is unavailable (no service on this machine) leaves the file as the only store: a name
// it lacks is absent for every caller, so the caller's own answer applies (RRS-N3007 for the HF token), and a delete
// or a listing warns nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_unavailable_keychain_leaves_the_file_as_the_only_store() {
    let paths = test_paths("sec-unavailable");
    let (running, _hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    install_fake_keychain(&running, FakeMode::Unavailable);
    assert_eq!(stored_value(&running, "hf_token"), None);
    let gated = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    assert_eq!(response_codes(&gated), ["RRS-N3007"]);
    let written = set(&running, "hf_token", SECRET_VALUE).await;
    assert_eq!(warning_codes(&written), ["RRS-S4001"]);
    assert!(written.diagnostics[0].message.contains("(no_service)"));
    let listing = run(&running, "secret.list", json!({})).await;
    assert_eq!(listed(&listing), [row("hf_token", "encrypted_file")]);
    assert!(listing.diagnostics.is_empty());
    let deleted = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(ok_result(&deleted)["removed"], json!(true));
    assert!(deleted.diagnostics.is_empty());
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// ---- secrets.enc and secrets.key on disk ----

// Acceptance (#74, triage of R25): both files are written 0600 through a private temporary file.
#[tokio::test(flavor = "multi_thread")]
async fn the_file_and_its_key_are_written_0600_through_a_temporary_file() {
    let paths = test_paths("sec-modes");
    let running = start_test_daemon(&paths).await;
    let secrets_path = encrypted_secrets_path(&paths);
    let key_path = secrets_key_path(&paths);
    // A leftover temporary file open to everyone, from a crash or someone else, is never written through.
    std::fs::create_dir_all(secrets_path.parent().unwrap()).unwrap();
    std::fs::write(tmp_beside(&secrets_path), b"planted").unwrap();
    std::fs::set_permissions(tmp_beside(&secrets_path), std::fs::Permissions::from_mode(0o666)).unwrap();
    // And a symbolic link planted at the key's temporary path is removed, never written through.
    let elsewhere = paths.data.join("elsewhere.txt");
    std::fs::create_dir_all(&paths.data).unwrap();
    std::fs::write(&elsewhere, b"untouched").unwrap();
    std::os::unix::fs::symlink(&elsewhere, tmp_beside(&key_path)).unwrap();
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    assert_eq!(std::fs::read(&elsewhere).unwrap(), b"untouched");
    assert!(!std::fs::symlink_metadata(&key_path).unwrap().file_type().is_symlink());
    assert_eq!(mode_of(&secrets_path), 0o600);
    assert_eq!(mode_of(&key_path), 0o600);
    assert!(!tmp_beside(&secrets_path).exists() && !tmp_beside(&key_path).exists());
    let on_disk = std::fs::read(&secrets_path).unwrap();
    assert!(
        !String::from_utf8_lossy(&on_disk).contains(SECRET_VALUE),
        "the file is sealed"
    );
    let key_text = std::fs::read_to_string(&key_path).unwrap();
    assert!(key_text.len() == 64 && key_text.bytes().all(|byte| byte.is_ascii_hexdigit()));
    // A rewrite keeps the key and the mode.
    assert!(set(&running, "archive.mysql", SECRET_VALUE).await.ok);
    assert_eq!(std::fs::read_to_string(&key_path).unwrap(), key_text);
    assert_eq!(mode_of(&secrets_path), 0o600);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Acceptance (#74, triage of R25): either file open to group or others is refused, before it is read or written.
#[tokio::test(flavor = "multi_thread")]
async fn either_file_open_to_group_or_others_is_refused_with_s4005() {
    let paths = test_paths("sec-too-open");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    for path in [encrypted_secrets_path(&paths), secrets_key_path(&paths)] {
        for loose_mode in [0o640, 0o604, 0o644] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(loose_mode)).unwrap();
            let before = std::fs::read(&path).unwrap();
            let listing = run(&running, "secret.list", json!({})).await;
            assert_eq!(response_codes(&listing), ["RRS-S4005"], "{path:?} {loose_mode:o}");
            assert!(
                listing.diagnostics[0]
                    .message
                    .contains(path.file_name().unwrap().to_str().unwrap())
            );
            let written = set(&running, "archive.mysql", SECRET_VALUE).await;
            assert_eq!(response_codes(&written), ["RRS-S4005"]);
            assert_eq!(
                std::fs::read(&path).unwrap(),
                before,
                "a refused file is never rewritten"
            );
            assert_eq!(mode_of(&path), loose_mode, "nor its mode changed");
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Decision 7 of 2026-12-17: a write while the file is refused (S4005) or unusable (S4006) is refused before anything
// changes, even when the keychain would take it: the file is never written over and the keychain gets nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_never_lands_while_the_file_is_refused() {
    let paths = test_paths("sec-write-refused");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    let keychain = install_fake_keychain(&running, FakeMode::Answers);
    let secrets_path = encrypted_secrets_path(&paths);
    std::fs::set_permissions(&secrets_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        response_codes(&set(&running, "hf_token", "replacement").await),
        ["RRS-S4005"]
    );
    std::fs::set_permissions(&secrets_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let sealed = std::fs::read(&secrets_path).unwrap();
    std::fs::write(&secrets_path, b"damaged").unwrap();
    assert_eq!(
        response_codes(&set(&running, "hf_token", "replacement").await),
        ["RRS-S4006"]
    );
    assert_eq!(std::fs::read(&secrets_path).unwrap(), b"damaged");
    assert!(!keychain.holds("hf_token"));
    std::fs::write(&secrets_path, &sealed).unwrap();
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 8.5 and 4.9 (round 3 of 2026-12-17): a missing secrets.enc is an empty store. A refused (S4005) or damaged
// (S4006) file fails a needed caller with its code (`get_secret`, `hf.license.check` even for a public model); an
// optional caller (GetSecret for a download) goes on without the secret and carries the code.
#[tokio::test(flavor = "multi_thread")]
async fn a_bad_file_stops_a_caller_that_needs_the_secret_and_not_an_optional_one() {
    let paths = test_paths("sec-bad-file-optional");
    let (running, _hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    let secrets_path = encrypted_secrets_path(&paths);
    assert!(!secrets_path.exists());
    assert_eq!(get_secret(&running.server.secrets, &paths, "hf_token").unwrap(), None);
    assert!(set(&running, "hf_token", HF_TOKEN).await.ok);
    insert_job(&running, ELSEWHERE_NODE_ID, "download", "running").await;
    let sealed = std::fs::read(&secrets_path).unwrap();
    for code in ["RRS-S4005", "RRS-S4006"] {
        if code == "RRS-S4005" {
            std::fs::set_permissions(&secrets_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        } else {
            std::fs::set_permissions(&secrets_path, std::fs::Permissions::from_mode(0o600)).unwrap();
            std::fs::write(&secrets_path, b"damaged").unwrap();
        }
        let needed = get_secret(&running.server.secrets, &paths, "hf_token").unwrap_err();
        assert_eq!(needed.code(), code);
        let optional = get_optional_secret(&running.server.secrets, &paths, "hf_token").unwrap();
        assert_eq!(optional.value, None);
        assert_eq!(optional.warning.unwrap().code, code);
        let open = run(&running, "hf.license.check", json!({"repo_id": OPEN_REPO})).await;
        assert_eq!(response_codes(&open), [code]);
        let gated = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
        assert_eq!(response_codes(&gated), [code]);
        let answer = answer_get_secret(&running.server, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
        assert!(answer.value.is_empty() && answer.expires_unix_ms == 0);
        assert_eq!(answer.diagnostic.unwrap().code, code);
    }
    std::fs::write(&secrets_path, &sealed).unwrap();
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(HF_TOKEN));
    stop_test_daemon(running).await;
    assert!(!everything_logged(&paths).contains(HF_TOKEN));
    remove_test_folder(&paths);
}

// B1 of the PR #323 review: a value past SECRET_VALUE_LIMIT_BYTES, or a name that is empty, too long or holds a
// control character, is RRS-C0002 before anything is stored, so no write can grow the file past what a read accepts.
// The refusal describes the argument by its length, never by its text.
#[tokio::test(flavor = "multi_thread")]
async fn a_value_or_name_the_stores_cant_keep_is_refused_before_anything_is_stored() {
    let paths = test_paths("sec-arguments");
    let running = start_test_daemon(&paths).await;
    let too_large = "v".repeat(SECRET_VALUE_LIMIT_BYTES + 1);
    let refused = set(&running, "hf_token", &too_large).await;
    assert_eq!(response_codes(&refused), ["RRS-C0002"]);
    assert!(
        refused.diagnostics[0].message.contains("65537 bytes"),
        "{}",
        refused.diagnostics[0].message
    );
    assert!(!encrypted_secrets_path(&paths).exists() && !secrets_key_path(&paths).exists());
    let long_name = "n".repeat(SECRET_NAME_LIMIT_BYTES + 1);
    for name in ["", long_name.as_str(), "adapter.a\nb.api_key", "tab\there"] {
        let refused = set(&running, name, SECRET_VALUE).await;
        assert_eq!(response_codes(&refused), ["RRS-C0002"], "{name:?}");
        assert!(!format!("{refused:?}").contains(SECRET_VALUE));
    }
    assert!(!encrypted_secrets_path(&paths).exists());
    let at_the_cap = "v".repeat(SECRET_VALUE_LIMIT_BYTES);
    let longest_name = "n".repeat(SECRET_NAME_LIMIT_BYTES);
    assert!(set(&running, &longest_name, &at_the_cap).await.ok);
    assert_eq!(
        stored_value(&running, &longest_name).as_deref(),
        Some(at_the_cap.as_str())
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N1 of the PR #323 review: a write that fails is RRS-S3005 ("a write failed"), never RRS-S4006, whose fix moves a
// healthy store aside. The store keeps what it held. A `.tmp` path that can't be removed (a folder planted there)
// makes the write fail even for root, who ignores folder permissions.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_fails_is_s3005_and_the_store_keeps_what_it_held() {
    let paths = test_paths("sec-write-fails");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    let secrets_path = encrypted_secrets_path(&paths);
    let before = std::fs::read(&secrets_path).unwrap();
    let blocked = tmp_beside(&secrets_path);
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("inside"), b"x").unwrap();
    let failed = set(&running, "archive.mysql", "another-value").await;
    assert_eq!(response_codes(&failed), ["RRS-S3005"]);
    let message = &failed.diagnostics[0].message;
    assert!(
        message.contains("couldn't be written") && message.contains("secrets.enc"),
        "{message}"
    );
    assert!(!message.contains("another-value"));
    assert_eq!(std::fs::read(&secrets_path).unwrap(), before);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    let deleted = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(response_codes(&deleted), ["RRS-S3005"]);
    std::fs::remove_dir_all(&blocked).unwrap();
    assert!(set(&running, "archive.mysql", "another-value").await.ok);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N9 of the PR #323 review: a crash between writing secrets.key and the first secrets.enc leaves the key alone. The
// next start reads an empty store, and the next write uses that key and succeeds.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_written_without_its_store_is_an_empty_store_the_next_write_fills() {
    let paths = test_paths("sec-key-only");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    stop_test_daemon(running).await;
    let key_before = std::fs::read(secrets_key_path(&paths)).unwrap();
    std::fs::remove_file(encrypted_secrets_path(&paths)).unwrap();
    let running = start_test_daemon(&paths).await;
    let listing = run(&running, "secret.list", json!({})).await;
    assert!(
        listed(&listing).is_empty() && listing.diagnostics.is_empty(),
        "{:?}",
        listing.diagnostics
    );
    assert_eq!(stored_value(&running, "hf_token"), None);
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    assert_eq!(
        std::fs::read(secrets_key_path(&paths)).unwrap(),
        key_before,
        "the key is kept, not replaced"
    );
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N12 of the PR #323 review: in the shipped state, a delete reads the file first, so a refused (S4005) or damaged
// (S4006) file fails it with that code and the file is never rewritten.
#[tokio::test(flavor = "multi_thread")]
async fn a_delete_on_a_refused_or_damaged_file_fails_with_its_code() {
    let paths = test_paths("sec-delete-bad-file");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    let secrets_path = encrypted_secrets_path(&paths);
    let sealed = std::fs::read(&secrets_path).unwrap();
    std::fs::set_permissions(&secrets_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let too_open = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(response_codes(&too_open), ["RRS-S4005"]);
    assert_eq!(std::fs::read(&secrets_path).unwrap(), sealed);
    std::fs::set_permissions(&secrets_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&secrets_path, b"damaged").unwrap();
    let damaged = run(&running, "secret.delete", json!({"name": "hf_token"})).await;
    assert_eq!(response_codes(&damaged), ["RRS-S4006"]);
    assert_eq!(std::fs::read(&secrets_path).unwrap(), b"damaged");
    std::fs::write(&secrets_path, &sealed).unwrap();
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N13 of the PR #323 review: a dry-run delete answers what the delete would: RRS-S4008 while the keychain isn't
// answering, `removed` from the file, and nothing removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_delete_warns_like_the_delete_and_removes_nothing() {
    let paths = test_paths("sec-dry-delete");
    let running = start_test_daemon(&paths).await;
    let keychain = install_fake_keychain(&running, FakeMode::NotAnswering);
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    let request = rastai_proto::commands::v1::ExecuteRequest {
        dry_run: true,
        ..execute_request("secret.delete", &json!({"name": "hf_token"}).to_string())
    };
    let dry = run_command(&running.server, &owner_principal(), request).await;
    assert_eq!(ok_result(&dry)["removed"], json!(true));
    assert_eq!(warning_codes(&dry), ["RRS-S4008"]);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    keychain.set_mode(FakeMode::Refuses);
    let request = rastai_proto::commands::v1::ExecuteRequest {
        dry_run: true,
        ..execute_request("secret.delete", &json!({"name": "hf_token"}).to_string())
    };
    let refused = run_command(&running.server, &owner_principal(), request).await;
    assert_eq!(response_codes(&refused), ["RRS-S4003"]);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N13 of the PR #323 review: a FIFO (or anything but a regular file) at secrets.enc or secrets.key is RRS-S4006
// (`damaged`) at once; opening it would wait for a writer forever.
#[tokio::test(flavor = "multi_thread")]
async fn a_fifo_in_place_of_either_file_is_s4006_and_never_hangs() {
    let paths = test_paths("sec-fifo");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    for path in [encrypted_secrets_path(&paths), secrets_key_path(&paths)] {
        let kept = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status().unwrap();
        assert!(made.success());
        let refused = list_within_seconds(&running, &path).unwrap();
        assert_eq!(refused.code, "RRS-S4006", "{path:?}");
        assert!(refused.message.contains("damaged"), "{}", refused.message);
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, kept).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

/// Lists the secrets on a thread of its own and waits FIFO_WAIT_SECONDS for its diagnostic (None when the listing
/// succeeded). An open that blocks can't be timed out from inside, so the wait is on the thread; when it runs out,
/// opening the FIFO's other end lets the blocked open return, so the thread ends and the test binary can exit, and
/// the test fails within seconds instead of hanging.
fn list_within_seconds(running: &RunningDaemon, fifo: &std::path::Path) -> Option<Diagnostic> {
    let server = running.server.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    let lister = std::thread::spawn(move || {
        let listing = list_secrets(&server.secrets, &server.paths);
        let _ = sender.send(listing.err().map(|error| server_error_diagnostic(&error)));
    });
    let answer = receiver.recv_timeout(std::time::Duration::from_secs(FIFO_WAIT_SECONDS));
    if answer.is_err() {
        let other_end = std::fs::OpenOptions::new().write(true).open(fifo);
        drop(other_end);
        lister.join().unwrap();
        panic!("secret.list blocked on the FIFO at {fifo:?} for {FIFO_WAIT_SECONDS} s");
    }
    lister.join().unwrap();
    answer.unwrap()
}

// Contracts 8.5: a damaged file, a wrong key or a missing key is S4006, and a missing key is never replaced by a new
// one over the old file.
#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_file_or_a_lost_key_is_s4006_and_never_a_new_key() {
    let paths = test_paths("sec-damaged");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", SECRET_VALUE).await.ok);
    let secrets_path = encrypted_secrets_path(&paths);
    let key_path = secrets_key_path(&paths);
    let sealed = std::fs::read(&secrets_path).unwrap();
    let key = std::fs::read(&key_path).unwrap();
    let mut flipped = sealed.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    std::fs::write(&secrets_path, &flipped).unwrap();
    assert_eq!(
        response_codes(&run(&running, "secret.list", json!({})).await),
        ["RRS-S4006"]
    );
    std::fs::write(&secrets_path, &sealed).unwrap();
    std::fs::write(&key_path, "0".repeat(64)).unwrap();
    assert_eq!(
        response_codes(&run(&running, "secret.list", json!({})).await),
        ["RRS-S4006"]
    );
    std::fs::remove_file(&key_path).unwrap();
    let written = set(&running, "archive.mysql", SECRET_VALUE).await;
    assert_eq!(response_codes(&written), ["RRS-S4006"]);
    assert!(!key_path.exists(), "no new key over the old file");
    assert_eq!(std::fs::read(&secrets_path).unwrap(), sealed);
    let restored = key_path.clone();
    std::fs::write(&restored, &key).unwrap();
    std::fs::set_permissions(&restored, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(SECRET_VALUE));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// ---- hf.login and hf.license.check against the fake Hub ----

fn repo(name: &str, gated: Option<GatedAccess>, redirect: Redirect) -> FakeRepo {
    let mut config = FakeFile::plain("config.json", b"{}".to_vec());
    config.redirect = redirect;
    FakeRepo {
        name: name.to_string(),
        commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
        files: vec![config],
        gated,
    }
}

fn granted_to(token: &str) -> Option<GatedAccess> {
    Some(GatedAccess {
        status: 403,
        granted_token: token.to_string(),
        resolve_only: true,
    })
}

/// A fake Hub that knows `HF_TOKEN` as `HF_USER`, with an open and a gated repository, and a daemon that asks it.
async fn daemon_with_fake_hub(paths: &DataPaths, probe_redirect: Redirect) -> (RunningDaemon, FakeHub) {
    let repos = vec![
        repo(OPEN_REPO, None, Redirect::None),
        repo(GATED_REPO, granted_to(HF_TOKEN), probe_redirect),
    ];
    let hub = FakeHub::start(repos).await;
    hub.add_account(HF_TOKEN, HF_USER);
    hub.add_account(OTHER_TOKEN, "someone-else");
    hub.set_license(OPEN_REPO, "apache-2.0", None);
    let running = start_test_daemon(paths).await;
    *running.server.hf_hub.write().unwrap() = HttpTarget::LoopbackHttp { port: hub.port() };
    (running, hub)
}

// Decision 3 of 2026-10-15: hf.login is verified against a fake Hub injected into the test daemon, and the journal
// holds the token redacted.
#[tokio::test(flavor = "multi_thread")]
async fn the_journal_holds_the_hf_token_redacted() {
    let paths = test_paths("sec-hf-login");
    let (running, hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    let login = run(&running, "hf.login", json!({"token": HF_TOKEN})).await;
    assert_eq!(ok_result(&login), json!({"username": HF_USER}));
    let asked = hub.requests();
    assert_eq!(asked[0].path, "/api/whoami-v2");
    assert_eq!(
        asked[0].authorization.as_deref(),
        Some(format!("Bearer {HF_TOKEN}").as_str())
    );
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(HF_TOKEN));
    let journal = journal_text(&running, &login.journal_id);
    assert!(journal.contains(REDACTED) && !journal.contains(HF_TOKEN), "{journal}");
    assert!(!everything_stored(&running, &paths).contains(HF_TOKEN));
    assert!(!format!("{login:?}").contains(HF_TOKEN));
    // A dry run asks the Hub and stores nothing.
    let request = rastai_proto::commands::v1::ExecuteRequest {
        dry_run: true,
        ..execute_request("hf.login", &json!({"token": OTHER_TOKEN}).to_string())
    };
    let dry = run_command(&running.server, &owner_principal(), request).await;
    assert_eq!(ok_result(&dry), json!({"username": "someone-else"}));
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(HF_TOKEN));
    stop_test_daemon(running).await;
    assert!(!everything_logged(&paths).contains(HF_TOKEN));
    remove_test_folder(&paths);
}

// Platform flow 1.4: a token the Hub refuses is RRS-N3007 with the fix hf.login, and it is never stored.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_the_hub_refuses_is_n3007_and_never_stored() {
    let paths = test_paths("sec-hf-refused");
    let (running, _hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    let login = run(&running, "hf.login", json!({"token": "hf_unknown_token"})).await;
    assert_eq!(response_codes(&login), ["RRS-N3007"]);
    assert_eq!(login.diagnostics[0].fix_command_id, "hf.login");
    assert!(!format!("{login:?}").contains("hf_unknown_token"));
    assert_eq!(stored_value(&running, "hf_token"), None);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Decision 2 of 2026-10-14: 429, 5xx and an unfollowed 3xx are not RRS-N3007. A busy or broken Hub is RRS-N3014 and a
// redirect on whoami or the metadata has its own code (decision 1 of 2026-12-17), never RRS-N3013; the token stays as
// it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_busy_broken_or_redirecting_hub_is_never_n3007() {
    let paths = test_paths("sec-hf-busy");
    let (running, hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    assert!(run(&running, "hf.login", json!({"token": HF_TOKEN})).await.ok);
    let answers = [
        (429, "RRS-N3014"),
        (500, "RRS-N3014"),
        (503, "RRS-N3014"),
        (302, CODE_HUB_API_REDIRECT),
    ];
    for (status, code) in answers {
        hub.answer_every_request_with(Some(status));
        let login = run(&running, "hf.login", json!({"token": OTHER_TOKEN})).await;
        assert_eq!(response_codes(&login), [code], "whoami answered {status}");
        let check = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
        assert_eq!(response_codes(&check), [code], "the metadata answered {status}");
        assert!(!format!("{login:?}{check:?}").contains(HF_TOKEN));
    }
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(HF_TOKEN));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Platform flow 1.4: an ungated model needs no token; a gated one without a token is RRS-N3007 with the fix hf.login;
// with access, the HEAD on one file answers and the check passes, with the model card's license.
#[tokio::test(flavor = "multi_thread")]
async fn the_license_check_asks_the_hub_with_the_stored_token() {
    let paths = test_paths("sec-hf-license");
    let (running, hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    let open = ok_result(&run(&running, "hf.license.check", json!({"repo_id": OPEN_REPO})).await);
    assert_eq!(open["accepted"], json!(true));
    assert_eq!(open["license"], json!("apache-2.0"));
    let no_token = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    assert_eq!(response_codes(&no_token), ["RRS-N3007"]);
    assert_eq!(no_token.diagnostics[0].fix_command_id, "hf.login");
    hub.set_license(GATED_REPO, "gemma", Some(LICENSE_LINK));
    assert!(run(&running, "hf.login", json!({"token": HF_TOKEN})).await.ok);
    let accepted = ok_result(&run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await);
    assert_eq!(accepted["accepted"], json!(true));
    assert_eq!(accepted["license"], json!("gemma"));
    assert_eq!(accepted["license_url"], json!(LICENSE_LINK));
    let probe = hub.file_requests("config.json").pop().unwrap();
    assert_eq!(probe.method, "HEAD");
    assert!(probe.path.ends_with("/resolve/main/config.json"), "{}", probe.path);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Orchestrator decision of 2026-12-18 (B2 of the PR #323 review): a license not accepted yet is an answer, not a
// failure. The result says `accepted: false` with the page to accept it on, the model card's link or else
// huggingface.co/<repo>, and nothing else: R2-2 of the review keeps RRS-N3005, an error, off a successful check (it
// is what a download gets on a 403, flow 1.5), so the result carries no diagnostic.
#[tokio::test(flavor = "multi_thread")]
async fn a_license_not_accepted_answers_false_with_its_link_and_no_diagnostic() {
    let paths = test_paths("sec-hf-403");
    let (running, hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    assert!(run(&running, "hf.login", json!({"token": OTHER_TOKEN})).await.ok);
    let fallback = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    let answer = ok_result(&fallback);
    assert_eq!(answer["accepted"], json!(false));
    assert_eq!(
        answer["license_url"],
        json!(format!("https://huggingface.co/{GATED_REPO}"))
    );
    assert!(fallback.diagnostics.is_empty(), "{:?}", fallback.diagnostics);
    let probe = hub.file_requests("config.json").pop().unwrap();
    assert_eq!(
        probe.authorization.as_deref(),
        Some(format!("Bearer {OTHER_TOKEN}").as_str())
    );
    hub.set_license(GATED_REPO, "gemma", Some(LICENSE_LINK));
    let linked = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    let answer = ok_result(&linked);
    assert_eq!(answer["accepted"], json!(false));
    assert_eq!(answer["license_url"], json!(LICENSE_LINK));
    assert_eq!(answer["license"], json!("gemma"));
    assert!(linked.diagnostics.is_empty(), "{:?}", linked.diagnostics);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N7 of the PR #323 review: the probe asks for a file the metadata lists, an LFS one first, so a gated repository
// without config.json (GGUF only) is checked too; a redirect off the Hub's host (the CDN) is access granted, and is
// never followed.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_off_the_hub_on_a_listed_lfs_file_is_access_granted() {
    let paths = test_paths("sec-hf-redirect");
    let mut weights = FakeFile::lfs("model.gguf", b"GGUF weights".to_vec());
    weights.redirect = Redirect::ToCdn;
    let readme = FakeFile::plain("README.md", b"# a GGUF-only model".to_vec());
    let gguf_repo = FakeRepo {
        name: GATED_REPO.to_string(),
        commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
        files: vec![readme, weights.clone()],
        gated: granted_to(HF_TOKEN),
    };
    let cdn = FakeHub::start(vec![]).await;
    let hub = FakeHub::start_with_cdn(vec![gguf_repo], &cdn).await;
    hub.add_account(HF_TOKEN, HF_USER);
    let running = start_test_daemon(&paths).await;
    *running.server.hf_hub.write().unwrap() = HttpTarget::LoopbackHttp { port: hub.port() };
    assert!(run(&running, "hf.login", json!({"token": HF_TOKEN})).await.ok);
    let accepted = ok_result(&run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await);
    assert_eq!(accepted["accepted"], json!(true));
    let probes = hub.file_requests("model.gguf");
    assert_eq!(probes.len(), 1);
    assert_eq!(probes[0].method, "HEAD");
    assert!(hub.file_requests("config.json").is_empty());
    assert!(cdn.requests().is_empty(), "the redirect is not followed");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N7 of the PR #323 review: a redirect with no Location, or one that stays on the Hub past HF_REDIRECT_LIMIT (a loop),
// says nothing about access: RRS-N3015, never "accepted". The loop is followed as the downloader follows it, the
// first request and HF_REDIRECT_LIMIT more.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_without_location_or_a_loop_on_the_hub_is_n3015_not_access() {
    for (redirect, requests) in [(Redirect::NoLocation, 1), (Redirect::LoopsToItself, 6)] {
        let paths = test_paths("sec-hf-hub-redirect");
        let (running, hub) = daemon_with_fake_hub(&paths, redirect).await;
        assert!(run(&running, "hf.login", json!({"token": HF_TOKEN})).await.ok);
        let check = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
        assert!(!check.ok, "{redirect:?}");
        assert_eq!(response_codes(&check), [CODE_HUB_API_REDIRECT], "{redirect:?}");
        assert_eq!(hub.file_requests("config.json").len(), requests, "{redirect:?}");
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }
}

// N7 of the PR #323 review: a path-only redirect (as a renamed repository answers) is followed on the Hub, and the
// answer at its end decides: 200 with a granted token is accepted, 403 with another is `accepted: false`. Every hop
// stays on the Hub and carries the token.
#[tokio::test(flavor = "multi_thread")]
async fn a_relative_redirect_is_followed_and_its_end_decides() {
    for (token, accepted) in [(HF_TOKEN, true), (OTHER_TOKEN, false)] {
        let paths = test_paths("sec-hf-relative");
        let (running, hub) = daemon_with_fake_hub(&paths, Redirect::PathToCommit).await;
        assert!(run(&running, "hf.login", json!({"token": token})).await.ok);
        let check = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
        assert_eq!(ok_result(&check)["accepted"], json!(accepted), "{token}");
        assert!(check.diagnostics.is_empty(), "{:?}", check.diagnostics);
        let hops = hub.file_requests("config.json");
        assert_eq!(hops.len(), 2);
        assert!(hops[0].path.contains("/resolve/main/"), "{}", hops[0].path);
        assert!(hops[1].path.contains("/resolve/0123456789abcdef"), "{}", hops[1].path);
        let bearer = format!("Bearer {token}");
        assert!(
            hops.iter()
                .all(|hop| hop.authorization.as_deref() == Some(bearer.as_str()))
        );
        stop_test_daemon(running).await;
        remove_test_folder(&paths);
    }
}

// N7 of the PR #323 review: the token goes only to the Hub. A redirect off it (the CDN) is access granted and never
// followed, so the CDN never sees a request, with or without the token.
#[tokio::test(flavor = "multi_thread")]
async fn the_probe_never_sends_the_token_off_the_hub() {
    let paths = test_paths("sec-hf-off-hub");
    let mut config = FakeFile::plain("config.json", b"{}".to_vec());
    config.redirect = Redirect::ToCdn;
    let gated = FakeRepo {
        files: vec![config],
        ..repo(GATED_REPO, granted_to(HF_TOKEN), Redirect::None)
    };
    let cdn = FakeHub::start(vec![]).await;
    let hub = FakeHub::start_with_cdn(vec![gated], &cdn).await;
    hub.add_account(HF_TOKEN, HF_USER);
    let running = start_test_daemon(&paths).await;
    *running.server.hf_hub.write().unwrap() = HttpTarget::LoopbackHttp { port: hub.port() };
    assert!(run(&running, "hf.login", json!({"token": HF_TOKEN})).await.ok);
    let check = run(&running, "hf.license.check", json!({"repo_id": GATED_REPO})).await;
    assert_eq!(ok_result(&check)["accepted"], json!(true));
    assert_eq!(hub.file_requests("config.json").len(), 1);
    assert!(cdn.requests().is_empty(), "nothing, and so no token, reaches the CDN");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N5 of the PR #323 review: a Hub answer is read up to HUB_ANSWER_LIMIT_BYTES; one past it is RRS-N3014, so a broken
// or hostile endpoint can't grow the daemon's memory, and nothing is stored.
#[tokio::test(flavor = "multi_thread")]
async fn a_hub_answer_past_its_cap_is_n3014() {
    let paths = test_paths("sec-hf-cap");
    let (running, hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    hub.answer_every_request_with_body_of(Some(HUB_ANSWER_LIMIT_BYTES + 1));
    let login = run(&running, "hf.login", json!({"token": HF_TOKEN})).await;
    assert_eq!(response_codes(&login), ["RRS-N3014"]);
    assert!(
        login.diagnostics[0].message.contains("4 MiB"),
        "{}",
        login.diagnostics[0].message
    );
    let check = run(&running, "hf.license.check", json!({"repo_id": OPEN_REPO})).await;
    assert_eq!(response_codes(&check), ["RRS-N3014"]);
    assert_eq!(stored_value(&running, "hf_token"), None);
    hub.answer_every_request_with_body_of(None);
    assert!(run(&running, "hf.login", json!({"token": HF_TOKEN})).await.ok);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N6 of the PR #323 review: a pasted token loses the spaces and newline around it; one that still isn't a token is
// RRS-C0002 before any request reaches the Hub, never RRS-N3014, and its text is never shown.
#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_token_is_trimmed_and_a_broken_one_never_reaches_the_hub() {
    let paths = test_paths("sec-hf-token-shape");
    let (running, hub) = daemon_with_fake_hub(&paths, Redirect::None).await;
    let pasted = format!("  {HF_TOKEN}\n");
    assert!(run(&running, "hf.login", json!({"token": pasted})).await.ok);
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(HF_TOKEN));
    let asked_before = hub.requests().len();
    let broken = format!("{HF_TOKEN}\nsecond-line");
    for token in [broken.as_str(), "   ", "hf_with a_space", "hf_\u{e9}t\u{e9}"] {
        let refused = run(&running, "hf.login", json!({"token": token})).await;
        assert_eq!(response_codes(&refused), ["RRS-C0002"], "{token:?}");
        assert!(!format!("{refused:?}").contains("second-line"));
    }
    let too_long = "h".repeat(1025);
    let refused = run(&running, "hf.login", json!({"token": too_long})).await;
    assert_eq!(response_codes(&refused), ["RRS-C0002"]);
    assert_eq!(hub.requests().len(), asked_before, "no refused token reached the Hub");
    assert_eq!(stored_value(&running, "hf_token").as_deref(), Some(HF_TOKEN));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Decision 4 of 2026-10-15 and 3 of 2026-12-17: the daemon's Hub API calls report egress under their own purpose, and
// the daemon puts each report on its bus as egress.active.
// The Hub here is an HTTPS address on loopback that accepts the connection and closes it: the report goes out once
// the connection opens, the TLS handshake fails (RRS-N3014), and nothing leaves the machine.
#[tokio::test(flavor = "multi_thread")]
async fn a_hub_call_reports_its_egress_on_the_bus() {
    let paths = test_paths("sec-egress");
    let running = start_quiet_test_daemon(&paths, &[]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            drop(connection);
        }
    });
    *running.server.hf_hub.write().unwrap() = HttpTarget::Https {
        host: "127.0.0.1".to_string(),
        port,
    };
    let mut events = subscribe(&running.server.bus);
    let login = run(&running, "hf.login", json!({"token": HF_TOKEN})).await;
    assert_eq!(response_codes(&login), ["RRS-N3014"]);
    let mut reported = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Some(Payload::EgressActive(active)) = event.payload.and_then(|payload| payload.payload) {
            reported.push((event.event_type, active));
        }
    }
    assert_eq!(reported.len(), 1, "{reported:?}");
    let (event_type, active) = &reported[0];
    assert_eq!(event_type, "egress.active");
    assert_eq!(
        (active.purpose.as_str(), active.host.as_str()),
        (HF_API_EGRESS_PURPOSE, "127.0.0.1")
    );
    assert_eq!(active.subject_id, login.journal_id);
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// ---- GetSecret ----

/// A run and its job of `kind` on `node_id`, written as `submit_job` writes them.
async fn insert_job(running: &RunningDaemon, node_id: &str, kind: &str, state: &str) {
    let run_row = RunRow {
        run_id: RUN_ID.to_string(),
        kind: "train".to_string(),
        state: "created".to_string(),
        project_id: String::new(),
        node_id: node_id.to_string(),
        parent_run_id: String::new(),
        record_hash: String::new(),
        acked_sequence: 0,
        created_unix_ms: now_unix_ms(),
        finished_unix_ms: None,
        pinned: false,
        archive_state: String::new(),
    };
    let job = JobRow {
        job_id: JOB_ID.to_string(),
        run_id: RUN_ID.to_string(),
        node_id: node_id.to_string(),
        kind: kind.to_string(),
        state: state.to_string(),
        pid: None,
        process_group_id: None,
        exit_code: None,
        error_code: String::new(),
    };
    let write = IndexWrite::Batch(vec![IndexWrite::UpsertRun(run_row), IndexWrite::UpsertJob(job)]);
    write_index(&running.server.store.index, write).await.unwrap();
}

/// The job row `insert_job` wrote, as the index holds it now.
fn the_job_row(running: &RunningDaemon) -> JobRow {
    let reader = open_index_reader(&running.server.store.index_readers).unwrap();
    get_job(&reader, JOB_ID).unwrap().unwrap()
}

fn ask(purpose: &str, job_id: &str) -> GetSecretRequest {
    GetSecretRequest {
        purpose: purpose.to_string(),
        job_id: job_id.to_string(),
    }
}

/// The refusal's code and its `{reason}` word (the end of RRS-S4007's message), after checking it hands out nothing.
fn refusal(running: &RunningDaemon, node_id: &str, request: &GetSecretRequest) -> (String, String) {
    let answer = answer_get_secret(&running.server, node_id, request);
    assert!(answer.value.is_empty() && answer.expires_unix_ms == 0);
    let diagnostic = answer.diagnostic.unwrap();
    assert!(!diagnostic.message.contains(HF_TOKEN));
    assert!(diagnostic.message.contains(&request.job_id), "{}", diagnostic.message);
    let reason = diagnostic.message.rsplit(": ").next().unwrap().trim_end_matches('.');
    (diagnostic.code, reason.to_string())
}

fn s4007(reason: &str) -> (String, String) {
    ("RRS-S4007".to_string(), reason.to_string())
}

// Acceptance (#74): GetSecret refuses unknown purposes. Decision 4 of 2026-12-17: also an unknown job, a job on another
// node, another kind, and a job that isn't running (finished or not started), each with RRS-S4007.
#[tokio::test(flavor = "multi_thread")]
async fn get_secret_refuses_unknown_purposes_other_kinds_and_unknown_jobs() {
    let paths = test_paths("sec-get-refused");
    let running = start_test_daemon(&paths).await;
    install_fake_keychain(&running, FakeMode::Answers);
    assert!(set(&running, "hf_token", HF_TOKEN).await.ok);
    insert_job(&running, ELSEWHERE_NODE_ID, "download", "running").await;
    for purpose in ["hf_upload", "archive", "mysql:prod", ""] {
        let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask(purpose, JOB_ID));
        assert_eq!(refused, s4007("unknown_purpose"), "{purpose}");
    }
    let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask("hf_download", UNKNOWN_JOB_ID));
    assert_eq!(refused, s4007("unknown_job"));
    let refused = refusal(&running, "node_another", &ask("hf_download", JOB_ID));
    assert_eq!(refused, s4007("other_node"));
    insert_job(&running, ELSEWHERE_NODE_ID, "train", "running").await;
    let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert_eq!(refused, s4007("purpose_not_allowed"));
    for not_running in ["succeeded", "failed", "cancelled", "queued", "paused", "lost"] {
        insert_job(&running, ELSEWHERE_NODE_ID, "download", not_running).await;
        let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
        assert_eq!(refused, s4007("job_not_running"), "a {not_running} job gets nothing");
    }
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// N2 of the PR #323 review: a download job that is still `starting` gets the token. A node-native download asks at
// once, and the daemon's index learns `running` only from the next heartbeat; the asking node is the job's own.
#[tokio::test(flavor = "multi_thread")]
async fn get_secret_hands_a_starting_download_job_the_token() {
    let paths = test_paths("sec-get-starting");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", HF_TOKEN).await.ok);
    insert_job(&running, ELSEWHERE_NODE_ID, "download", "starting").await;
    let answer = answer_get_secret(&running.server, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert_eq!(answer.value, HF_TOKEN);
    assert!(answer.diagnostic.is_none() && answer.expires_unix_ms > now_unix_ms());
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// M2-19: the daemon launches downloads, and its row stays `queued` until the node's StartJob answer is recorded, while
// the node's job already asks for its token. A queued job whose StartJob is in flight is starting: it gets the token,
// and the same queued row before or after that launch gets nothing.
#[tokio::test(flavor = "multi_thread")]
async fn get_secret_hands_a_download_in_launch_the_token() {
    let paths = test_paths("sec-get-in-launch");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", HF_TOKEN).await.ok);
    insert_job(&running, ELSEWHERE_NODE_ID, "download", "queued").await;
    set_job_in_launch(&running.server, JOB_ID);
    let answer = answer_get_secret(&running.server, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert_eq!(answer.value, HF_TOKEN);
    let refused = refusal(&running, "node_another", &ask("hf_download", JOB_ID));
    assert_eq!(refused, s4007("other_node"));
    // Another job in launch hands this queued one nothing: the window is the one job's.
    set_job_in_launch(&running.server, UNKNOWN_JOB_ID);
    let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert_eq!(refused, s4007("job_not_running"));
    set_job_in_launch(&running.server, "");
    let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert_eq!(refused, s4007("job_not_running"));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The window closes on a launch whose StartJob failed: the job stays queued and gets nothing. The node the row names
// has no link, so StartJob fails at once; the scheduler never launches a job there on its own.
#[tokio::test(flavor = "multi_thread")]
async fn get_secret_refuses_a_download_whose_start_job_failed() {
    let paths = test_paths("sec-get-launch-failed");
    let running = start_test_daemon(&paths).await;
    assert!(set(&running, "hf_token", HF_TOKEN).await.ok);
    insert_job(&running, ELSEWHERE_NODE_ID, "download", "queued").await;
    let spec = JobSpec {
        job_id: JOB_ID.to_string(),
        run_id: RUN_ID.to_string(),
        kind: JobKind::Download as i32,
        arguments_json: "{}".to_string(),
        ..JobSpec::default()
    };
    write_download_spec(&running.server.paths, &spec).unwrap();
    let job = the_job_row(&running);
    launch_job(&running.server, &job).await;
    assert!(!job_is_in_launch(&running.server, JOB_ID));
    assert_eq!(
        the_job_row(&running).state,
        "queued",
        "a failed StartJob leaves it queued"
    );
    let refused = refusal(&running, ELSEWHERE_NODE_ID, &ask("hf_download", JOB_ID));
    assert_eq!(refused, s4007("job_not_running"));
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// The mark of a job in launch goes when it is dropped, so a launch future that is dropped or panics mid-call leaves no
// job in launch.
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_or_panicking_launch_leaves_no_job_in_launch() {
    let paths = test_paths("sec-in-launch-dropped");
    let running = start_test_daemon(&paths).await;
    let server = running.server.clone();
    let (marked, marked_here) = tokio::sync::oneshot::channel();
    let pending = tokio::spawn(async move {
        let _in_launch = mark_job_in_launch(&server, JOB_ID);
        let _ = marked.send(());
        std::future::pending::<()>().await;
    });
    marked_here.await.unwrap();
    assert!(job_is_in_launch(&running.server, JOB_ID));
    pending.abort();
    let _ = pending.await;
    assert!(!job_is_in_launch(&running.server, JOB_ID), "dropped");
    let server = running.server.clone();
    let panicked = tokio::spawn(async move {
        let _in_launch = mark_job_in_launch(&server, JOB_ID);
        panic!("a launch that panics mid-call");
    });
    assert!(panicked.await.is_err());
    assert!(!job_is_in_launch(&running.server, JOB_ID), "panicked");
    stop_test_daemon(running).await;
    remove_test_folder(&paths);
}

// Contracts 4.9: a download job of the asking node gets the token for hf_download, with its expiry, over node-hub.sock
// with the node's session token; without the token the call never runs (RRS-N0009).
#[tokio::test(flavor = "multi_thread")]
async fn get_secret_hands_a_download_job_the_token_for_a_short_while() {
    let paths = test_paths("sec-get-token");
    let running = start_quiet_test_daemon(&paths, &[]).await;
    let node_id = running.embedded_node.node_id.clone();
    insert_job(&running, &node_id, "download", "running").await;
    let none_yet = answer_get_secret(&running.server, &node_id, &ask("hf_download", JOB_ID));
    assert!(
        none_yet.value.is_empty() && none_yet.diagnostic.is_none(),
        "no token: a public model needs none"
    );
    assert!(set(&running, "hf_token", HF_TOKEN).await.ok);
    let channel = connect_grpc_channel(&node_hub_socket_path(&paths)).await.unwrap();
    let mut hub = NodeHubServiceClient::new(channel);
    let refused = hub.get_secret(ask("hf_download", JOB_ID)).await.unwrap_err();
    assert!(refused.message().starts_with("RRS-N0009"), "{}", refused.message());
    let session_token = running.server.nodes.links.lock().unwrap()[0].session_token.clone();
    let request = request_with_session_token(ask("hf_download", JOB_ID), &session_token).unwrap();
    let before = now_unix_ms();
    let answer = hub.get_secret(request).await.unwrap().into_inner();
    assert_eq!(answer.value, HF_TOKEN);
    assert!(answer.diagnostic.is_none());
    let lifetime_ms = GET_SECRET_LIFETIME_SECONDS * 1000;
    assert!(answer.expires_unix_ms >= before + lifetime_ms && answer.expires_unix_ms <= now_unix_ms() + lifetime_ms);
    stop_test_daemon(running).await;
    assert!(!everything_logged(&paths).contains(HF_TOKEN));
    remove_test_folder(&paths);
}
