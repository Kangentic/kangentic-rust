//! What this crate asks of the computer and of the rest of the app.

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::board_prompts::PasteFailure;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_diagnostics::artifacts::outside::ProjectDatabases;
use kangentic_mobile_protocol::crypto::random::RandomSource;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_types::LocalArtifactSummary;
use rusqlite::Connection;
use serde_json::Value;

use crate::error::{ArtifactError, Result, failed};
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
        Ok(hex(&self.random::<N>()?))
    }
}

/// `bytes.toString('hex')`
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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
    async fn paste(&self, paste: AgentPaste) -> Result<(), PasteFailure<ArtifactError>>;
}

/// A paste that did not go in, as its sender hears of it.
pub(crate) fn paste_failed(failure: PasteFailure<ArtifactError>) -> ArtifactError {
    match failure {
        PasteFailure::Submit { message, .. } => ArtifactError::Refused(message),
        PasteFailure::Other(error) => error,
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
    fn set_local_artifacts(&self, task_id: &str, summaries: &[LocalArtifactSummary]) -> Result<bool> {
        in_project(&*self.databases, &self.project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            Ok(tasks.set_local_artifacts(task_id, summaries)?)
        })
    }
}
