use std::pin::{Pin, pin};
use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_shared_types::{
    PermissionMode, ResolvedExecutionTarget, SessionIdCreation, SessionIdCreationOutcome,
};
use tokio::sync::oneshot;
use uuid::Uuid;

/// What a launch says about itself before the id of its conversation is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshLaunch {
    pub permission_mode: PermissionMode,
    pub non_interactive: Option<bool>,
    /// The prompt on the command line. `None` without one, or for one that is typed in later.
    pub prompt: Option<String>,
}

/// Where a CLI makes an empty conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateSessionRequest {
    pub cli_path: String,
    pub working_directory: String,
    /// Where the CLI runs when that is not this computer.
    pub place: Option<CliPlace>,
    /// The agent server to make it on, for a session that runs there. The launch goes along, for an adapter that
    /// has the server start the first turn.
    pub server: Option<(ResolvedExecutionTarget, FreshLaunch)>,
}

/// The answer to a [`CreateSessionRequest`]. An error counts as `failed`.
pub type SessionIdRead<Failure> =
    Pin<Box<dyn Future<Output = Result<SessionIdCreation, Failure>> + Send>>;

/// How an agent names a new conversation.
pub trait FreshSessionAgent: Send + Sync + 'static {
    type Failure: Send + 'static;

    /// Whether the CLI takes an id the app chose.
    fn supports_caller_session_id(&self) -> bool;

    /// Whether the CLI can make an empty conversation and say its id.
    fn can_create_session_id(&self) -> bool {
        false
    }

    /// Whether this launch reports the id by itself, so that none has to be made.
    fn reports_launch_session_id(&self, _launch: &FreshLaunch) -> bool {
        false
    }

    /// Makes an empty conversation. Asked only of an agent that [can](Self::can_create_session_id).
    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<Self::Failure>;

    /// Drops a conversation on an agent server whose launch was called off.
    fn abandon_fresh_session(&self, _session_id: &str, _server: &ResolvedExecutionTarget) {}
}

/// The id of a new conversation, and how it came to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshAgentSessionId {
    pub agent_session_id: Option<String>,
    pub session_id_creation: SessionIdCreationOutcome,
}

impl FreshAgentSessionId {
    const fn none(session_id_creation: SessionIdCreationOutcome) -> Self {
        Self {
            agent_session_id: None,
            session_id_creation,
        }
    }
}

impl From<SessionIdCreation> for FreshAgentSessionId {
    fn from(creation: SessionIdCreation) -> Self {
        match creation {
            SessionIdCreation::Ok { agent_session_id } => Self {
                agent_session_id: Some(agent_session_id),
                session_id_creation: SessionIdCreationOutcome::Ok,
            },
            SessionIdCreation::Failed { .. } => Self::none(SessionIdCreationOutcome::Failed),
            SessionIdCreation::Timeout { .. } => Self::none(SessionIdCreationOutcome::Timeout),
            SessionIdCreation::NoId { .. } => Self::none(SessionIdCreationOutcome::NoId),
            SessionIdCreation::NotAsked { .. } => Self::none(SessionIdCreationOutcome::NotAsked),
        }
    }
}

/// The id for a new conversation: one made here, or one the CLI makes. Has to be called inside a tokio runtime.
///
/// `aborted` ends when the launch is called off, which is answered at once. The CLI may take 20 seconds and runs
/// on. A conversation it still makes on an agent server is dropped, because its first turn may run there.
pub async fn resolve_fresh_agent_session_id<Agent: FreshSessionAgent>(
    agent: &Arc<Agent>,
    launch: &FreshLaunch,
    cli_path: &str,
    working_directory: &str,
    place: Option<&CliPlace>,
    server: Option<&ResolvedExecutionTarget>,
    aborted: impl Future<Output = ()> + Send,
) -> FreshAgentSessionId {
    if agent.supports_caller_session_id() {
        return FreshAgentSessionId {
            agent_session_id: Some(Uuid::new_v4().to_string()),
            session_id_creation: SessionIdCreationOutcome::NotAsked,
        };
    }
    if !agent.can_create_session_id() || agent.reports_launch_session_id(launch) {
        return FreshAgentSessionId::none(SessionIdCreationOutcome::NotAsked);
    }
    let mut aborted = pin!(aborted);
    let was_aborted = std::future::poll_fn(|context| {
        let is_over = aborted.as_mut().poll(context).is_ready();
        std::task::Poll::Ready(is_over)
    });
    if was_aborted.await {
        return FreshAgentSessionId::none(SessionIdCreationOutcome::Aborted);
    }
    let creation = agent.create_session_id(CreateSessionRequest {
        cli_path: cli_path.to_owned(),
        working_directory: working_directory.to_owned(),
        place: place.cloned(),
        server: server.map(|server| (server.clone(), launch.clone())),
    });
    let (made, mut answer) = oneshot::channel();
    let (agent, server) = (Arc::clone(agent), server.cloned());
    tokio::spawn(async move {
        let failed = FreshAgentSessionId::none(SessionIdCreationOutcome::Failed);
        let result = creation.await.map_or(failed, FreshAgentSessionId::from);
        // Nobody waits for it any more, so nobody else can drop it.
        if let Err(late) = made.send(result)
            && let (Some(session_id), Some(server)) = (late.agent_session_id, server)
            && !session_id.is_empty()
        {
            agent.abandon_fresh_session(&session_id, &server);
        }
    });
    tokio::select! {
        biased;
        result = &mut answer => {
            result.unwrap_or(FreshAgentSessionId::none(SessionIdCreationOutcome::Failed))
        }
        () = aborted => {
            answer.close();
            // It may have been made just before.
            answer.try_recv().unwrap_or(FreshAgentSessionId::none(SessionIdCreationOutcome::Aborted))
        }
    }
}
