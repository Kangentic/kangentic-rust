//! What any part of the app asks of the app itself: its projects, their databases, the settings, the running
//! sessions, and a word to the windows. The core answers, and a test hands in a stand-in.
//!
//! [`PartError`] is why such a part did not do what it was asked.

mod error;

use async_trait::async_trait;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_shared_types::{AppConfig, ArtifactsConfig, Project, Session};
use rusqlite::Connection;
use serde_json::Value;

pub use error::PartError;

/// The databases of the projects.
pub trait ProjectDatabases: Send + Sync {
    /// `getExistingProjectDb(projectId)`: does `work` on a project's database. A project that was deleted
    /// has none, and then nothing runs.
    ///
    /// # Errors
    ///
    /// When the database does not open.
    fn with_existing(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), PartError>;

    /// `getProjectRepos(context, projectId)`: does `work` on a project's database, and makes one where there
    /// is none.
    ///
    /// # Errors
    ///
    /// When the database does not open.
    fn with_project(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), PartError>;
}

impl dyn ProjectDatabases {
    /// What `work` answers with the project's database, or `None` for a project that has none.
    ///
    /// # Errors
    ///
    /// When the database does not open, or `work` fails.
    pub fn in_existing<T, Failure: Into<PartError>>(
        &self,
        project_id: &str,
        work: impl Fn(&Connection) -> Result<T, Failure>,
    ) -> Result<Option<T>, PartError> {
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
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError>;

    /// `projectRepo.list().length > 0`
    ///
    /// # Errors
    ///
    /// When the global database cannot be read.
    fn has_any(&self) -> Result<bool, PartError>;

    /// `context.currentProjectId`
    fn current(&self) -> Option<String>;
}

/// The app's settings.
pub trait Settings: Send + Sync {
    /// `configManager.load()`: the settings with no project's own on top. Changes of the design guide that are
    /// no changes are left out, as `storedDesignGuideChanges` does.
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

    /// `broadcast(mainWindow, channel, ...args)`: the main window and every other window that listens.
    fn broadcast(&self, channel: &str, arguments: &[Value]);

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
    ) -> Result<String, PartError>;
}
