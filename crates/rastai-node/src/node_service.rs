//! The tonic `NodeService` (contracts 4.4): one short function per RPC, each calling the module that owns it
//! (layout: rust-node-gateway-proto.md section 7.1). A refusal comes back as a `Diagnostic` in the response with
//! gRPC status OK, because the call itself ran (contracts 4).
//!
//! The three streams run on a task of their own each, feeding a small channel that tonic drains: `WatchRunEvents`
//! (run_events.rs), `WatchLive` (live.rs) and `EnsureEnvironment` (environments.rs). When the daemon drops a stream,
//! the channel closes and its task ends; an environment sync ends with it, its uv killed.

use std::sync::Arc;

use rastai_core::wire::diagnostic_to_proto;
use rastai_proto::events::v1::EventRecord;
use rastai_proto::node::v1::node_service_server::NodeService;
use rastai_proto::node::v1::{
    EnsureEnvironmentEvent, EnsureEnvironmentRequest, EnvironmentProgress, GetHardwareRequest, GetHardwareResponse,
    HandshakeRequest, HandshakeResponse, JobInfo, JobSpec, ListJobsRequest, ListJobsResponse, LiveEvent,
    SignalJobRequest, SignalJobResponse, WatchLiveRequest, WatchRunEventsRequest, ensure_environment_event,
};
use tokio::sync::mpsc;
use tonic::codegen::BoxStream;
use tonic::codegen::tokio_stream::StreamExt;
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use crate::environments::{ensure_environment, list_environments};
use crate::error::{NodeError, node_error_diagnostic};
use crate::handshake::answer_handshake;
use crate::jobs::supervisor::{list_jobs, signal_job, start_job};
use crate::live::watch_live;
use crate::node::{NodeState, current_hardware, current_telemetry};
use crate::run_events::watch_run_events;

/// How many records or events a stream holds before its task waits for the daemon to read. The file is the buffer for
/// records, and the live queues for events, so this only smooths the hand-over.
const STREAM_CHANNEL_CAPACITY: usize = 64;

/// The NodeService server's handle on the node's state.
pub(crate) struct NodeServiceHandler {
    state: Arc<NodeState>,
}

impl NodeServiceHandler {
    pub(crate) fn new(state: Arc<NodeState>) -> NodeServiceHandler {
        NodeServiceHandler { state }
    }
}

#[tonic::async_trait]
impl NodeService for NodeServiceHandler {
    async fn handshake(&self, request: Request<HandshakeRequest>) -> Result<Response<HandshakeResponse>, Status> {
        Ok(Response::new(answer_handshake(&self.state, request.get_ref())))
    }

    async fn get_hardware(
        &self,
        _request: Request<GetHardwareRequest>,
    ) -> Result<Response<GetHardwareResponse>, Status> {
        let response = GetHardwareResponse {
            hardware: Some(current_hardware(&self.state)),
            telemetry: Some(current_telemetry(&self.state)),
            // One entry per environment id, the folder its jobs would run in (contracts 4.4, M2-19).
            environments: list_environments(&self.state).await,
        };
        Ok(Response::new(response))
    }

    async fn start_job(&self, request: Request<JobSpec>) -> Result<Response<JobInfo>, Status> {
        Ok(Response::new(start_job(&self.state, request.into_inner()).await))
    }

    async fn signal_job(&self, request: Request<SignalJobRequest>) -> Result<Response<SignalJobResponse>, Status> {
        let message = request.into_inner();
        let diagnostic = signal_job(&self.state, &message.job_id, message.signal()).await;
        Ok(Response::new(SignalJobResponse { diagnostic }))
    }

    async fn list_jobs(&self, _request: Request<ListJobsRequest>) -> Result<Response<ListJobsResponse>, Status> {
        let jobs = list_jobs(&self.state);
        Ok(Response::new(ListJobsResponse { jobs }))
    }

    type WatchRunEventsStream = BoxStream<EventRecord>;

    async fn watch_run_events(
        &self,
        request: Request<WatchRunEventsRequest>,
    ) -> Result<Response<Self::WatchRunEventsStream>, Status> {
        let message = request.into_inner();
        let (sender, receiver) = mpsc::channel(STREAM_CHANNEL_CAPACITY);
        let state = Arc::clone(&self.state);
        tokio::spawn(async move {
            watch_run_events(&state, &message.run_id, message.after_sequence, sender).await;
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(receiver).map(Ok))))
    }

    type WatchLiveStream = BoxStream<LiveEvent>;

    async fn watch_live(&self, _request: Request<WatchLiveRequest>) -> Result<Response<Self::WatchLiveStream>, Status> {
        let (sender, receiver) = mpsc::channel(STREAM_CHANNEL_CAPACITY);
        let state = Arc::clone(&self.state);
        tokio::spawn(async move {
            watch_live(&state.live, sender).await;
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(receiver).map(Ok))))
    }

    type EnsureEnvironmentStream = BoxStream<EnsureEnvironmentEvent>;

    async fn ensure_environment(
        &self,
        request: Request<EnsureEnvironmentRequest>,
    ) -> Result<Response<Self::EnsureEnvironmentStream>, Status> {
        let message = request.into_inner();
        let (sender, receiver) = mpsc::channel(STREAM_CHANNEL_CAPACITY);
        let state = Arc::clone(&self.state);
        tokio::spawn(async move {
            stream_environment(&state, message, sender).await;
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(receiver).map(Ok))))
    }
}

/// Runs `ensure_environment` and forwards its progress, then the info or the failure, onto the stream. The ensure is
/// polled the whole time, also while an item waits for room on a slow daemon's stream, so uv's output keeps draining
/// (environments.rs drops uv lines a full channel can't take). When the daemon drops the stream the ensure is dropped
/// with it, which kills a running uv.
async fn stream_environment(
    state: &NodeState,
    request: EnsureEnvironmentRequest,
    outgoing: mpsc::Sender<EnsureEnvironmentEvent>,
) {
    let environment_id = request.environment_id.clone();
    let (progress_sender, mut progress) = mpsc::channel(STREAM_CHANNEL_CAPACITY);
    let ensure = ensure_environment(state, request, progress_sender);
    tokio::pin!(ensure);
    let mut last_progress: Option<EnvironmentProgress> = None;
    let mut waiting: Option<EnvironmentProgress> = None;
    let outcome = loop {
        tokio::select! {
            outcome = &mut ensure => break outcome,
            Some(item) = progress.recv(), if waiting.is_none() => waiting = Some(item),
            permit = outgoing.reserve(), if waiting.is_some() => {
                let (Ok(permit), Some(item)) = (permit, waiting.take()) else {
                    return;
                };
                last_progress = Some(item.clone());
                permit.send(progress_event(item));
            }
            _ = outgoing.closed() => return,
        }
    };
    // An item that was waiting for room, and progress sent just before the ensure ended, are still to go.
    if let Some(item) = waiting.take() {
        last_progress = Some(item.clone());
        if outgoing.send(progress_event(item)).await.is_err() {
            return;
        }
    }
    while let Ok(item) = progress.try_recv() {
        last_progress = Some(item.clone());
        if outgoing.send(progress_event(item)).await.is_err() {
            return;
        }
    }
    let last_event = match outcome {
        Ok(info) => EnsureEnvironmentEvent {
            payload: Some(ensure_environment_event::Payload::Info(info)),
        },
        Err(error) => progress_event(failure_progress(&environment_id, last_progress, &error)),
    };
    let _ = outgoing.send(last_event).await;
}

/// The stream's last item for a failure: the step that failed (the last one sent; empty for a refusal before any) with
/// the error's diagnostic (contracts 4.4).
fn failure_progress(
    requested_environment_id: &str,
    last_progress: Option<EnvironmentProgress>,
    error: &NodeError,
) -> EnvironmentProgress {
    let (environment_id, step) = match last_progress {
        Some(progress) => (progress.environment_id, progress.state),
        None => (requested_environment_id.to_string(), String::new()),
    };
    EnvironmentProgress {
        environment_id,
        state: step,
        fraction: 0.0,
        message: String::new(),
        diagnostic: Some(diagnostic_to_proto(&node_error_diagnostic(error))),
    }
}

fn progress_event(progress: EnvironmentProgress) -> EnsureEnvironmentEvent {
    EnsureEnvironmentEvent {
        payload: Some(ensure_environment_event::Payload::Progress(progress)),
    }
}
