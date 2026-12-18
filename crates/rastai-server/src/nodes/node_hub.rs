//! `NodeHubService`, the daemon's side of the calls nodes make (contracts 3.2 and 4.4; layout:
//! rust-control-plane.md 8.1), served on `node-hub.sock`. The embedded node dials it once the daemon has handshaken;
//! a remote node reaches it through its SSH session (M9).
//!
//! - **Every call carries the session token** in `rastai-session-token`. A call without the current session's token
//!   is refused with `RRS-N0009` as gRPC `UNAUTHENTICATED`: the call never ran, so there is no answer to put a
//!   diagnostic in (contracts 4). The node beats at once when a daemon handshakes, so that beat can arrive while the
//!   handshake's answer is still on its way back; a call for a node that is handshaking waits up to
//!   `HANDSHAKE_SETTLE_MS` for the session before it is judged.
//! - **`Heartbeat`** notes the beat (the link's watch counts missed ones, node_links.rs), publishes the telemetry as
//!   the ephemeral `node.heartbeat`, and turns the node's job list into `job.state_changed` records (reconcile.rs):
//!   the node's job states are in no log, so heartbeats are how the daemon learns them (contracts 7.3). The effects
//!   run on a task of their own: the node's hub client gives up on a call after a few seconds, and the server then
//!   drops the call's handler, which must never stop a beat halfway (a job's end recorded but its run never
//!   settled). The answer still waits for them, so a beat that was answered has been applied.
//! - **`GetSecret`** (contracts 4.9, M2-18) hands a value to a job only for a purpose its kind allows: `hf_download`
//!   to a `download` job that runs on the asking node (starting or running), the Hugging Face token read through
//!   the secret stores (secrets.rs). The value lives in the node's memory until `expires_unix_ms`,
//!   `GET_SECRET_LIFETIME_SECONDS` from now, when the node asks again; it never reaches a log or an event here.
//!   Anything else gets no value and `RRS-S4007`. No token stored is an empty value with no diagnostic: a public
//!   model downloads without one.
//! - **`ExecuteCommand`** answers `RRS-P1004` in M1: a call names its plugin only once plugin modules exist (M4), and
//!   the daemon runs no command without a principal.
//!
//! The handler holds the server weakly, so a connection the node keeps open never keeps a stopping daemon's store
//! from closing (shutdown.rs).

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use rastai_core::paths::node_hub_socket_path;
use rastai_core::states::parse_job_state;
use rastai_core::time::now_unix_ms;
use rastai_core::wire::diagnostic_to_proto;
use rastai_diag::diagnostic::{Diagnostic, diagnostic};
use rastai_diag::logger::log_warn;
use rastai_node::handshake::session_token_from_metadata;
use rastai_proto::commands::v1::{ExecuteRequest, ExecuteResponse};
use rastai_proto::common::v1::{EventClass, JobState, NodeState, NodeTelemetry};
use rastai_proto::events::v1::event_payload::Payload;
use rastai_proto::events::v1::{BusEvent, EventPayload};
use rastai_proto::node::v1::node_hub_service_server::{NodeHubService, NodeHubServiceServer};
use rastai_proto::node::v1::{GetSecretRequest, GetSecretResponse, HeartbeatRequest, HeartbeatResponse};
use rastai_transport::grpc_channel::serve_grpc_on_socket;
use rastai_transport::local_socket::bind_local_socket;
use tokio::task::JoinHandle;
use tonic::{Request, Response, Status};

use crate::error::{ServerError, server_error_diagnostic};
use crate::events::bus::publish;
use crate::nodes::node_links::{link_state, node_of_session_token, note_heartbeat, session_token_is_current};
use crate::nodes::reconcile::{SnapshotScope, apply_job_snapshot, read_job};
use crate::scheduler::queue::job_is_in_launch;
use crate::secrets::{HF_TOKEN_ACCOUNT, get_optional_secret};
use crate::server_state::Server;
use crate::shutdown::wait_until_stopping;

const CODE_SESSION_TOKEN_REFUSED: &str = "RRS-N0009";
/// How long a call for a handshaking node waits for the handshake to finish, and how often it looks.
const HANDSHAKE_SETTLE_MS: u64 = 2000;
const HANDSHAKE_SETTLE_POLL_MS: u64 = 10;
const CODE_PLUGIN_COMMAND_NOT_AVAILABLE: &str = "RRS-P1004";
/// A secret refused to a job: an unknown purpose, a purpose its kind doesn't allow, or a job the daemon doesn't know
/// (contracts 4.9). A Diagnostic in the response, not a gRPC error (contracts 4).
const CODE_SECRET_REFUSED: &str = "RRS-S4007";
const GET_SECRET_CALL: &str = "NodeHubService.GetSecret";
/// How long a node keeps a value from `GetSecret` before it asks again: long enough for a download's listing and its
/// first files, short enough that a token deleted with `secret.delete` stops being used soon after.
pub const GET_SECRET_LIFETIME_SECONDS: i64 = 900;
const MILLISECONDS_PER_SECOND: i64 = 1000;
/// The one purpose M2 answers (contracts 4.9), and the job kind it is for.
const HF_DOWNLOAD_PURPOSE: &str = "hf_download";
const DOWNLOAD_JOB_KIND: &str = "download";
/// The `{reason}` words of `RRS-S4007` (contracts 4.9), the only text its refusals carry.
pub const REASON_UNKNOWN_PURPOSE: &str = "unknown_purpose";
pub const REASON_PURPOSE_NOT_ALLOWED: &str = "purpose_not_allowed";
pub const REASON_UNKNOWN_JOB: &str = "unknown_job";
pub const REASON_JOB_NOT_RUNNING: &str = "job_not_running";
pub const REASON_OTHER_NODE: &str = "other_node";
/// The job states in which a job's process runs on the node: the daemon records `starting` until the node's next
/// report says `running`, and a download asks for its token as soon as it starts.
const RUNNING_JOB_STATES: &[JobState] = &[JobState::Starting, JobState::Running];
const HEARTBEAT_CALL: &str = "NodeHubService.Heartbeat";
const EXECUTE_COMMAND_CALL: &str = "NodeHubService.ExecuteCommand";
const NODE_HEARTBEAT_EVENT: &str = "node.heartbeat";
/// The bus source of what a node reports (contracts 7.2).
const NODE_SOURCE_PREFIX: &str = "node:";

/// The `NodeHubService` handler: the server, held weakly (see the top).
struct NodeHubHandler {
    server: Weak<Server>,
}

/// Serves `NodeHubService` on `node-hub.sock` until the daemon stops. A stale socket from a crashed daemon is
/// replaced; the daemon lock guarantees it is no live daemon's.
pub fn serve_node_hub(server: &Arc<Server>) -> Result<JoinHandle<()>, ServerError> {
    let listener = bind_local_socket(&node_hub_socket_path(&server.paths))?;
    let handler = NodeHubHandler {
        server: Arc::downgrade(server),
    };
    let router = tonic::transport::Server::builder().add_service(NodeHubServiceServer::new(handler));
    let mut shutdown = server.shutdown.subscribe();
    let task = tokio::spawn(async move {
        tokio::select! {
            served = serve_grpc_on_socket(listener, router) => {
                if let Err(error) = served {
                    log_warn("node-hub.sock stopped serving", &[("code", error.code())]);
                }
            }
            () = wait_until_stopping(&mut shutdown) => {}
        }
    });
    Ok(task)
}

#[tonic::async_trait]
impl NodeHubService for NodeHubHandler {
    async fn heartbeat(&self, request: Request<HeartbeatRequest>) -> Result<Response<HeartbeatResponse>, Status> {
        let server = self.live_server()?;
        let session_token = session_token_from_metadata(request.metadata());
        let beat = request.into_inner();
        if !session_is_current(&server, &beat.node_id, session_token.as_deref()).await {
            return Err(token_refused(HEARTBEAT_CALL));
        }
        let node_id = beat.node_id.clone();
        let effects = tokio::spawn(async move { apply_heartbeat(&server, beat).await });
        if effects.await.is_err() {
            log_warn("a heartbeat's effects stopped halfway", &[("node_id", &node_id)]);
        }
        Ok(Response::new(HeartbeatResponse {}))
    }

    async fn get_secret(&self, request: Request<GetSecretRequest>) -> Result<Response<GetSecretResponse>, Status> {
        let server = self.live_server()?;
        let session_token = session_token_from_metadata(request.metadata());
        let Some(node_id) = node_of_session_token(&server, session_token.as_deref()) else {
            return Err(token_refused(GET_SECRET_CALL));
        };
        Ok(Response::new(answer_get_secret(
            &server,
            &node_id,
            &request.into_inner(),
        )))
    }

    async fn execute_command(&self, request: Request<ExecuteRequest>) -> Result<Response<ExecuteResponse>, Status> {
        let server = self.live_server()?;
        let session_token = session_token_from_metadata(request.metadata());
        if node_of_session_token(&server, session_token.as_deref()).is_none() {
            return Err(token_refused(EXECUTE_COMMAND_CALL));
        }
        let command_id = request.into_inner().command_id;
        let refusal = diagnostic(CODE_PLUGIN_COMMAND_NOT_AVAILABLE, &[("command_id", &command_id)]);
        let response = ExecuteResponse {
            ok: false,
            diagnostics: vec![diagnostic_to_proto(&refusal)],
            ..ExecuteResponse::default()
        };
        Ok(Response::new(response))
    }
}

impl NodeHubHandler {
    /// The server while the daemon runs; a call that arrives while it stops is turned away.
    fn live_server(&self) -> Result<Arc<Server>, Status> {
        self.server
            .upgrade()
            .ok_or_else(|| Status::unavailable("the daemon is stopping"))
    }
}

/// True when the token is the node's current session's; while the node is handshaking, waits for it first (see
/// the top).
async fn session_is_current(server: &Server, node_id: &str, session_token: Option<&str>) -> bool {
    let deadline = Instant::now() + Duration::from_millis(HANDSHAKE_SETTLE_MS);
    loop {
        if session_token_is_current(server, node_id, session_token) {
            return true;
        }
        let handshaking = link_state(server, node_id) == Some(NodeState::Handshaking);
        if !handshaking || Instant::now() > deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(HANDSHAKE_SETTLE_POLL_MS)).await;
    }
}

/// One heartbeat's effects, in this order: the telemetry on the bus, the link's clock and telemetry (what
/// `node.status` reads, so a reader that sees the beat there knows its bus event is out), then the job states.
pub async fn apply_heartbeat(server: &Arc<Server>, beat: HeartbeatRequest) {
    if let Some(telemetry) = beat.telemetry.clone() {
        publish_telemetry(server, &beat.node_id, telemetry);
    }
    note_heartbeat(server, &beat.node_id, beat.telemetry).await;
    apply_job_snapshot(server, &beat.node_id, &beat.jobs, SnapshotScope::TheseJobs).await;
}

/// The answer to one `GetSecret` from `node_id`'s current session (see the top). The generated `GetSecretResponse`
/// derives Debug, which prints `value`, so an answer is never logged or formatted, here or by the node.
pub fn answer_get_secret(server: &Server, node_id: &str, request: &GetSecretRequest) -> GetSecretResponse {
    if let Err(reason) = check_secret_purpose(server, node_id, request) {
        let refusal = diagnostic(
            CODE_SECRET_REFUSED,
            &[
                ("purpose", &request.purpose),
                ("job_id", &request.job_id),
                ("reason", reason),
            ],
        );
        return refused_secret(&refusal);
    }
    // Optional (contracts 4.9, 8.5): a public model downloads without a token, so a token never saved, a keychain that
    // isn't answering, or a refused or damaged file is an empty value and the node goes on; a bad file's code comes
    // with it so the download can say why a gated file then fails.
    match get_optional_secret(&server.secrets, &server.paths, HF_TOKEN_ACCOUNT) {
        Ok(found) => match found.value {
            Some(value) => GetSecretResponse {
                value,
                expires_unix_ms: now_unix_ms() + GET_SECRET_LIFETIME_SECONDS * MILLISECONDS_PER_SECOND,
                diagnostic: None,
            },
            None => GetSecretResponse {
                diagnostic: found.warning.as_ref().map(diagnostic_to_proto),
                ..GetSecretResponse::default()
            },
        },
        Err(error) => refused_secret(&server_error_diagnostic(&error)),
    }
}

/// Ok when the purpose is one the job's kind allows and the job runs on the asking node; else why not.
fn check_secret_purpose(server: &Server, node_id: &str, request: &GetSecretRequest) -> Result<(), &'static str> {
    if request.purpose != HF_DOWNLOAD_PURPOSE {
        return Err(REASON_UNKNOWN_PURPOSE);
    }
    let Some(job) = read_job(server, &request.job_id) else {
        return Err(REASON_UNKNOWN_JOB);
    };
    if job.node_id != node_id {
        return Err(REASON_OTHER_NODE);
    }
    if job.kind != DOWNLOAD_JOB_KIND {
        return Err(REASON_PURPOSE_NOT_ALLOWED);
    }
    let state = parse_job_state(&job.state);
    let running = state.is_some_and(|state| RUNNING_JOB_STATES.contains(&state));
    // A queued row whose StartJob is in flight is starting on the node; only the answer isn't recorded yet.
    let starting = state == Some(JobState::Queued) && job_is_in_launch(server, &job.job_id);
    if !(running || starting) {
        return Err(REASON_JOB_NOT_RUNNING);
    }
    Ok(())
}

fn refused_secret(refusal: &Diagnostic) -> GetSecretResponse {
    GetSecretResponse {
        value: String::new(),
        expires_unix_ms: 0,
        diagnostic: Some(diagnostic_to_proto(refusal)),
    }
}

/// `node.heartbeat`, ephemeral: the dashboard's telemetry (contracts 7.3).
fn publish_telemetry(server: &Server, node_id: &str, telemetry: NodeTelemetry) {
    let event = BusEvent {
        bus_sequence: 0,
        event_type: NODE_HEARTBEAT_EVENT.to_string(),
        event_class: EventClass::Ephemeral as i32,
        subject_id: node_id.to_string(),
        source: format!("{NODE_SOURCE_PREFIX}{node_id}"),
        emitted_unix_ms: now_unix_ms(),
        payload: Some(EventPayload {
            payload: Some(Payload::NodeHeartbeat(telemetry)),
        }),
    };
    publish(&server.bus, event);
}

/// `RRS-N0009` as the call's gRPC status, its code first so the node's log names it.
fn token_refused(call: &str) -> Status {
    let refusal = diagnostic(CODE_SESSION_TOKEN_REFUSED, &[("service", call)]);
    Status::unauthenticated(format!("{CODE_SESSION_TOKEN_REFUSED}: {}", refusal.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_call_names_its_code_and_the_call() {
        let status = token_refused(HEARTBEAT_CALL);
        assert_eq!(status.code(), tonic::Code::Unauthenticated);
        assert!(status.message().starts_with("RRS-N0009: "), "{}", status.message());
        assert!(status.message().contains(HEARTBEAT_CALL), "{}", status.message());
    }
}
