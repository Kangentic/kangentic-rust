//! What the tools do in one project (`mcp-project-context.ts`): its settings, and what follows when an agent changes
//! its board.
//!
//! It stays on the app's own thread, as the parts it works with do. The server's tools reach it through
//! [`ToolContexts`].

mod app;
mod app_thread;
mod board;
mod landed;
mod reads;
mod settings;
mod tasks;
mod tool_context;

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;
use kangentic_app_config::config::BoardFileError;
use kangentic_artifact_store::error::ArtifactError;
use kangentic_mobile_protocol::events::event::BoardChange;
use kangentic_remote_hosts::host_paths::AgentPaths;
use kangentic_remote_hosts::host_transfer::HostAccess;
use kangentic_search_index::calls::CallError;
use kangentic_shared_types::Project;
use serde_json::Value;

pub use self::app::{
    AgentLinks, AgentMessages, AgentMove, AgentSlotSessions, Approvals, BoardRows, ContextApp, Designs,
    GuideEdit, MovedSettings, RunningAgents, SavedFiles, TaskWork,
};
pub use self::app_thread::{AppThread, AppThreadWork, app_thread};
pub use self::landed::{AppApprovals, AppDesigns, AppFiles, AppMessages, AppRows, PromptWindows};
pub use self::reads::{ReadSessionSummaries, ReadTaskKnowledge, TaskKnowledgeRead};
pub use self::settings::AgentSlotsReading;
pub use self::tasks::MoveOptions;
pub use self::tool_context::{ToolCommands, ToolContexts};

/// Why something a tool asked for did not happen. The text is the one the agent reads.
#[derive(Debug, thiserror::Error)]
pub enum ContextError {
    #[error(transparent)]
    BoardFile(#[from] BoardFileError),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error(transparent)]
    Index(#[from] CallError),
    /// Another part of the app failed.
    #[error("{0}")]
    App(Box<dyn Error>),
}

/// One project, for as long as a call of a tool goes on.
#[derive(Clone)]
pub struct ProjectContext {
    app: ContextApp,
    project_id: String,
    project_path: String,
    paths: AgentPaths,
}

impl fmt::Debug for ProjectContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = formatter.debug_struct("ProjectContext");
        shown
            .field("project_id", &self.project_id)
            .finish_non_exhaustive()
    }
}

impl ProjectContext {
    /// `buildCommandContextForProject`. `None` when the app does not know the project.
    ///
    /// # Errors
    /// When the app's projects cannot be read.
    pub fn of(app: ContextApp, project_id: &str) -> Result<Option<Self>, ContextError> {
        let project = app.projects.get(project_id)?;
        Ok(project.map(|project| Self::of_project(app, project)))
    }

    /// The same for a project that was read already.
    #[must_use]
    pub fn of_project(app: ContextApp, project: Project) -> Self {
        let remote = project.remote.flatten();
        Self {
            paths: AgentPaths::for_project(&project.path, remote.as_ref(), app.platform),
            app,
            project_id: project.id,
            project_path: project.path,
        }
    }

    /// `getProjectPath`
    #[must_use]
    pub fn project_path(&self) -> &str {
        &self.project_path
    }

    /// `agentPaths`: where the project's agents find its files.
    #[must_use]
    pub const fn agent_paths(&self) -> &AgentPaths {
        &self.paths
    }

    /// `hostAccess`: the project's host. `None` for a project on this computer.
    #[must_use]
    pub fn host_access(&self) -> Option<Arc<dyn HostAccess>> {
        (self.app.hosts)(self.paths.host_id.as_deref()?)
    }

    fn is_open(&self) -> bool {
        self.app.projects.current().as_deref() == Some(&*self.project_id)
    }

    /// Tells the main window. What is told ends with the project.
    fn push(&self, channel: &str, about: &[&str]) {
        let mut arguments: Vec<Value> = about.iter().map(|&text| text.into()).collect();
        arguments.push(self.project_id.as_str().into());
        self.app.announcements.send_to_renderer(channel, &arguments);
    }

    /// `boardEvents.emitBoardChanged`
    fn board_changed(&self, change: BoardChange, ids: Vec<String>) {
        self.app.announcements.board_changed(BoardChanged {
            project_id: self.project_id.clone(),
            change,
            ids,
        });
    }
}
