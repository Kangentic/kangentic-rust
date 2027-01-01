//! What a start on an SSH host asks of the crate that keeps the hosts.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli::cli_target::SshCliPlace;
use kangentic_shared_types::{RemoteResumeSeed, StoredCliTarget};

use crate::spawn::start_error::{LiveRefusal, StartError};

/// `RemoteSessionRegistration`
#[derive(Debug, Clone)]
pub struct RemoteRegistration {
    pub host_id: String,
    pub session_id: String,
    pub place: SshCliPlace,
    /// The session's folder on this computer.
    pub local_session_directory: String,
    pub status_output_path: String,
    /// More files of that folder to send, relative to it.
    pub extra_files: Vec<String>,
    pub launcher: Option<RemoteLauncher>,
    pub transcripts: TranscriptRequest,
    pub agent_session_id: Option<String>,
    /// The agent runs there already.
    pub reattach: bool,
    /// The folder the host copies before the agent starts.
    pub resume_seed: Option<RemoteResumeSeed>,
}

/// The file that starts an agent whose command is too long to type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteLauncher {
    pub file_path: String,
    /// `None` when the host has it already.
    pub contents: Option<String>,
}

/// The arguments of `remoteTranscriptSource`. The one who registers the session calls it, and asks it for the
/// files of [`RemoteRegistration::agent_session_id`].
#[derive(Debug, Clone)]
pub struct TranscriptRequest {
    /// The adapter's name in the agent registry. `None` for a session with no agent.
    pub agent_name: Option<String>,
    pub cwd: String,
    pub cli_target: StoredCliTarget,
}

/// `RemoteSessionRelay`
pub trait RemoteSessions {
    /// Puts the session's files on the host and starts to listen for what its hooks publish.
    fn register(
        &self,
        registration: RemoteRegistration,
    ) -> LocalBoxFuture<'static, Result<(), StartError>>;

    /// `void release(sessionId)`: starts to let go of the session, and does not wait for it.
    fn release(&self, session_id: &str);
}

/// `LetGoTerminal`: a terminal on a host that no session uses and that was not heard to have exited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LetGoTerminal {
    /// When its first kill was sent, in milliseconds since 1970. `None` when it never got one.
    pub kill_sent_at_ms: Option<i64>,
    /// Its agent was told to exit, and the kill waits until it had some time for it.
    pub parked: bool,
}

/// `LiveRefusalInput`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRefusalInput {
    pub host_id: String,
    pub task_id: String,
    pub project_id: String,
    pub session_id: String,
}

/// `SiblingHostRemoval`: when the host is told to forget an earlier session of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiblingHostRemoval {
    Now,
    AtExit,
    Keep,
}

/// `live-spawn-refusal.ts`
pub trait LiveRefusals {
    /// `settle(input)`: gets the task's earlier terminal out of the way, if it may. `unsettledRefusal()` when
    /// the app has no settler yet.
    fn settle(&self, input: LiveRefusalInput) -> LocalBoxFuture<'static, LiveRefusal>;

    /// `siblingHostRemoval(siblingId, heldHere, liveSessionIds)`
    fn sibling_host_removal(
        &self,
        sibling_id: &str,
        held_here: &[String],
        live_session_ids: Option<&[String]>,
    ) -> SiblingHostRemoval;
}

/// A session on a host that has to be let go of once.
pub(crate) struct RemoteHold {
    pub(crate) remote: Option<Rc<dyn RemoteSessions>>,
    pub(crate) session_id: String,
    pub(crate) is_released: std::cell::Cell<bool>,
}

impl RemoteHold {
    pub(crate) fn release(&self) {
        if self.is_released.replace(true) {
            return;
        }
        if let Some(remote) = &self.remote {
            remote.release(&self.session_id);
        }
    }
}
