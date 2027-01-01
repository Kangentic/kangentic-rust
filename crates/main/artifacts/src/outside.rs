//! What this crate asks of the computer and of the rest of the app.

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::board_prompts::{PasteFailure, TaskSendTarget};
use kangentic_app_traits::{PartError, ProjectDatabases};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_design_serve::DesignServes;
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use kangentic_protocol::crypto::random::RandomSource;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_types::LocalArtifactSummary;
use rusqlite::Connection;
use serde_json::Value;

use crate::error::{Result, failed};
use crate::service::TaskArtifactIndex;

/// The clock and the random bytes, which a test chooses.
#[derive(Clone)]
pub struct Machine {
    pub clock: Arc<dyn Clock>,
    pub random: Arc<dyn RandomSource>,
}

impl Machine {
    /// `Date.now()`
    pub(crate) fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    /// `new Date().toISOString()`
    pub(crate) fn now(&self) -> String {
        to_iso_string(Timestamp::from_millisecond(self.now_ms()).unwrap_or_default())
    }

    /// `randomBytes(N)`
    pub(crate) fn random<const N: usize>(&self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.random
            .fill(&mut bytes)
            .map_err(|error| failed(&error.to_string()))?;
        Ok(bytes)
    }

    /// `randomBytes(N).toString('hex')`
    pub(crate) fn random_hex<const N: usize>(&self) -> Result<String> {
        Ok(bytes_to_hex(&self.random::<N>()?))
    }
}

/// The windows of the app that show artifacts.
pub trait ViewWindows: Send + Sync {
    /// `broadcast(mainWindow, channel, event)`: the main window and every other window that listens.
    fn broadcast(&self, channel: &str, event: Value);

    /// Whether a person can see a window: it is there, shown and not minimized.
    fn is_on_screen(&self, window_id: u32) -> bool;
}

/// A message for the terminal of an agent.
pub struct AgentPaste {
    pub session_id: String,
    pub text: String,
    pub source: &'static str,
    /// The owner wrote it.
    pub is_from_person: bool,
    /// Called at the Enter, which can be long before the agent proves that it took the message.
    pub on_entered: Option<Box<dyn FnOnce() + Send>>,
}

/// Puts messages into the terminals of agents.
#[async_trait]
pub trait AgentTerminals: Send + Sync {
    /// `terminalSubmit.submitContent`, as a bracketed paste with the `paste` verifier of the session's agent.
    /// The words of a [`PasteFailure::Submit`] are those of `translatePasteSubmitError`.
    async fn paste(&self, paste: AgentPaste) -> Result<(), PasteFailure<PartError>>;
}

/// A paste that did not go in, as its sender hears of it.
pub(crate) fn paste_failed(failure: PasteFailure<PartError>) -> PartError {
    match failure {
        PasteFailure::Submit { message, .. } => PartError::Refused(message),
        PasteFailure::Other(error) => error,
    }
}

/// The agents that take messages, and the terminals they run in: `SessionManager` and the agents' adapters.
#[async_trait]
pub trait TaskAgents: Send + Sync {
    /// `findLiveSessionByTaskId(taskId)?.id`
    fn live_session(&self, task_id: &str) -> Option<String>;

    /// `isWritable`
    fn is_writable(&self, session_id: &str) -> bool;

    /// `hasAgentLeft`: the agent ended, and its shell is still open.
    async fn has_agent_left(&self, session_id: &str) -> bool;

    /// `isLaunchLinePending`: its shell may still run the line that starts the agent.
    fn is_launch_line_pending(&self, session_id: &str) -> bool;

    /// `retireAgentlessSession`
    fn retire(&self, session_id: &str);

    /// `taskSendTarget(context, taskId)`
    fn send_target(&self, task_id: &str) -> TaskSendTarget;

    /// `getSessionCommandCwd`
    fn command_folder(&self, session_id: &str) -> Option<String>;

    /// `pasteQueuesMidTurn`: the agent takes a paste typed during a turn with its next tool result.
    fn takes_paste_at_tool_result(&self, session_id: &str) -> bool;

    /// `reportsCompaction` of the agent that runs in the session.
    fn reports_compaction(&self, session_id: &str) -> bool;

    /// `runsCallsInOrder` of the agent that runs in the session.
    fn runs_calls_in_order(&self, session_id: &str) -> bool;
}

/// The task whose next agent a message waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldFor {
    pub project_id: String,
    pub task_id: String,
    /// The live session it waits for, when there is one.
    pub sent_to_session: Option<String>,
}

/// The messages that wait for an agent: `held-messages.ts`.
pub trait HeldMessages: Send + Sync {
    /// `holdTaskMessage`: the id of the row that holds the message.
    ///
    /// # Errors
    /// [`PartError::Refused`] with the reason when it is not held, and any failure of the database.
    fn hold(&self, held_for: &HeldFor, message: &str) -> Result<String>;

    /// `handOverHeldMessages`: gives what is held to a live agent.
    fn hand_over(&self, held_for: &HeldFor);

    /// `isHeldRowClaimed`: a delivery that has begun carries the row.
    fn is_claimed(&self, task_id: &str, row_id: &str) -> bool;
}

/// The images a person pasted or dropped, which the app saved in a folder of its own.
#[async_trait]
pub trait PastedImages: Send + Sync {
    /// `isPastedImagePath`: whether a path is a file in that folder, and nothing else on the disk.
    fn is_pasted_image(&self, path: &str) -> bool;

    /// `readPastedImage`: `None` for an image that is gone.
    async fn read(&self, path: &str) -> Option<Vec<u8>>;
}

/// The session whose agent is to open files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFileTarget {
    pub project_path: String,
    pub session_id: String,
    pub agent_folder: String,
}

/// A file for an agent to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub name: String,
    pub content: Vec<u8>,
}

/// A file where an agent can open it.
pub struct DeliveredFile {
    /// How the agent names it.
    pub agent_path: String,
    /// Takes the file back. Nothing happens until it is polled.
    pub remove: BoxFuture<'static, ()>,
}

/// Puts files where the agent of a session opens them.
#[async_trait]
pub trait SessionFiles: Send + Sync {
    /// `deliverSessionFiles(target, files)`: an answer for each file, in their order. `None` is a file that the
    /// project's host did not take.
    ///
    /// # Errors
    /// When a file cannot be written on this computer. Then none of them stays.
    async fn deliver(
        &self,
        target: SessionFileTarget,
        files: Vec<SessionFile>,
    ) -> Result<Vec<Option<DeliveredFile>>>;
}

/// What a Design agent is told of the build that is served for it.
#[async_trait]
pub trait ServeLines: Send + Sync {
    /// `designServeLineFor(projectPath, taskId)`
    async fn line(&self, project_path: Option<&str>, task_id: &str) -> Option<String>;
}

#[async_trait]
impl ServeLines for DesignServes {
    async fn line(&self, project_path: Option<&str>, task_id: &str) -> Option<String> {
        self.design_serve_line_for(project_path, task_id).await
    }
}

/// The locks that hold a task still while something changes it.
pub trait TaskLocks: Send + Sync {
    /// The waiting half of `withTaskLock(taskId, work)`. The lock is let go when the answer is dropped.
    fn lock(&self, task_id: &str) -> BoxFuture<'static, Box<dyn Send>>;
}

/// What `work` answers with a project's database: `getProjectDb(projectId)`.
pub(crate) fn in_project<T>(
    databases: &dyn ProjectDatabases,
    project_id: &str,
    work: impl Fn(&Connection) -> Result<T>,
) -> Result<T> {
    let mut done = None;
    databases.with_project(project_id, &mut |connection| done = Some(work(connection)))?;
    done.unwrap_or_else(|| Err(failed("The project has no database")))
}

/// The artifact index in the database of a project.
pub struct ProjectArtifactIndex {
    pub databases: Arc<dyn ProjectDatabases>,
    pub project_id: String,
}

impl TaskArtifactIndex for ProjectArtifactIndex {
    fn set_local_artifacts(
        &self,
        task_id: &str,
        summaries: &[LocalArtifactSummary],
    ) -> Result<bool> {
        in_project(&*self.databases, &self.project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            Ok(tasks.set_local_artifacts(task_id, summaries)?)
        })
    }
}
