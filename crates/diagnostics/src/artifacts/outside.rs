//! What other parts of the app do for the artifacts and the Design agent.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::launch::ConversationResume;
use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;
use kangentic_shared_types::{AppConfig, ArtifactsConfig, Number, Project, Session, SessionUsage};
use rusqlite::Connection;
use serde_json::Value;

use super::ArtifactError;

/// The databases of the projects.
pub trait ProjectDatabases: Send + Sync {
    /// `getExistingProjectDb(projectId)`: does `work` on a project's database. A project that was deleted
    /// has none, and then nothing runs.
    ///
    /// # Errors
    ///
    /// When the database does not open.
    fn with_existing(&self, project_id: &str, work: &mut dyn FnMut(&Connection))
    -> Result<(), ArtifactError>;

    /// `getProjectRepos(context, projectId)`: does `work` on a project's database, and makes one where there
    /// is none.
    ///
    /// # Errors
    ///
    /// When the database does not open.
    fn with_project(&self, project_id: &str, work: &mut dyn FnMut(&Connection)) -> Result<(), ArtifactError>;
}

impl dyn ProjectDatabases {
    /// What `work` answers with the project's database, or `None` for a project that has none.
    ///
    /// # Errors
    ///
    /// When the database does not open, or `work` fails.
    pub fn in_existing<T, Failure: Into<ArtifactError>>(
        &self,
        project_id: &str,
        work: impl Fn(&Connection) -> Result<T, Failure>,
    ) -> Result<Option<T>, ArtifactError> {
        let mut done = None;
        self.with_existing(project_id, &mut |connection| done = Some(work(connection)))?;
        done.transpose().map_err(Into::into)
    }
}

/// The projects the app knows.
pub trait Projects: Send + Sync {
    /// `projectRepo.getById(projectId)`
    ///
    /// # Errors
    ///
    /// When the global database cannot be read.
    fn get(&self, project_id: &str) -> Result<Option<Project>, ArtifactError>;

    /// `projectRepo.list().length > 0`
    ///
    /// # Errors
    ///
    /// When the global database cannot be read.
    fn has_any(&self) -> Result<bool, ArtifactError>;

    /// `context.currentProjectId`
    fn current(&self) -> Option<String>;
}

/// The app's settings.
pub trait Settings: Send + Sync {
    /// `configManager.load()`: the settings with no project's own on top.
    fn load(&self) -> AppConfig;

    /// `configManager.getEffectiveConfig(projectPath)`
    fn effective(&self, project_path: Option<&str>) -> AppConfig;

    /// `configManager.save({ artifacts })`: saves the members that are set, and leaves the others. Whether
    /// it reached the disk.
    fn save_artifacts(&self, artifacts: ArtifactsConfig) -> bool;
}

/// The app's windows, and whoever else follows a board.
pub trait Announcements: Send + Sync {
    /// `sendToRenderer(mainWindow, channel, ...args)`
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]);

    /// `broadcast(mainWindow, channel)`: the main window and every other window that listens.
    fn broadcast(&self, channel: &str);

    /// `boardEvents.emitBoardChanged(event)`
    fn board_changed(&self, event: BoardChanged);
}

/// The terminals the app runs, as `SessionManager` answers for them.
#[async_trait]
pub trait Sessions: Send + Sync {
    /// `getSession`
    fn get(&self, session_id: &str) -> Option<Session>;

    /// `getSessionAgentName`
    fn agent_name(&self, session_id: &str) -> Option<String>;

    /// `getSessionProjectId`
    fn project_id(&self, session_id: &str) -> Option<String>;

    /// `getSessionTaskId`
    fn task_id(&self, session_id: &str) -> Option<String>;

    /// `getDesignAgentFor`: the task a Design agent's session draws for.
    fn design_agent_for(&self, session_id: &str) -> Option<String>;

    /// `getRawScrollback(sessionId, { tailChars })`: the end of what the terminal printed, or all of it.
    async fn raw_scrollback(
        &self,
        session_id: &str,
        tail_characters: Option<usize>,
    ) -> Result<String, ArtifactError>;
}

/// What only the sessions of a Design agent are asked.
pub trait DesignerSessions: Sessions {
    /// `getUsageCache()[sessionId]`
    fn usage(&self, session_id: &str) -> Option<SessionUsage>;

    /// `getToolCallCount`
    fn tool_call_count(&self, session_id: &str) -> Number;

    /// `getCompactionCount`
    fn compaction_count(&self, session_id: &str) -> Number;
}

/// The adapters of the agents, `agentRegistry`.
pub trait Agents: Send + Sync {
    /// `get`
    fn get(&self, name: &str) -> Option<Arc<dyn ArtifactAgent>>;

    /// `list`: the names, in the order of the registry.
    fn names(&self) -> Vec<String>;
}

/// One agent, as far as its `AgentAdapter` is asked here.
#[async_trait]
pub trait ArtifactAgent: Send + Sync {
    /// `sessionType`: the word its sessions are filed under.
    fn session_type(&self) -> String;

    /// Whether it has `parseTranscript` or `parseTranscriptWindow`, so its messages are read from its files.
    fn reads_transcripts(&self) -> bool;

    /// Whether it has `artifactPublishing`.
    fn publishes_artifacts(&self) -> bool;

    /// `remoteCliName`: what its program is called on a host.
    fn remote_cli_name(&self) -> Option<String>;

    /// `detect(override)`: whether its program is on this computer.
    async fn is_installed(&self, override_path: Option<&str>) -> Result<bool, ArtifactError>;
}

/// One agent as the Design agent, as far as its `AgentAdapter` is asked here.
#[async_trait]
pub trait DesignAdapter: ArtifactAgent {
    /// `name`
    fn name(&self) -> &str;

    /// How a conversation of the agent is found again.
    fn conversation_resume(&self) -> ConversationResume;

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`
    ///
    /// # Errors
    ///
    /// When the agent's folders cannot be read.
    async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<String>, ArtifactError>;
}
