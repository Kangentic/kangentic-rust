//! A project as the server's tools ask for it.
//!
//! What has to answer at once reads the database on the caller's own thread. Only what answers later goes to the
//! app's thread, so no thread ever stands still for it.

use std::sync::Arc;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::Platform;
use kangentic_app_config::databases::Databases;
use kangentic_db_repositories::RepositoryError;
use kangentic_diagnostics::artifacts::outside::Projects;
use kangentic_remote_hosts::host_paths::AgentPaths;
use kangentic_shared_types::{Project, Swimlane, Task};
use kangentic_tool_server::context::{Answering, CallFacts, CommandContext, CommandResponse};
use kangentic_tool_server::error::ToolError;
use rusqlite::Connection;
use serde_json::{Map, Value};

use super::ProjectContext;
use super::app_thread::AppThread;

/// The commands behind the tools (`commandHandlers`). What answers later runs on the app's thread.
pub trait ToolCommands: Send + Sync {
    /// Whether a command has this name.
    fn has(&self, command: &str) -> bool;

    /// `commandHandlers[command]`
    fn run(
        &self,
        project: ProjectContext,
        command: String,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>>;

    /// `resolveColumn`
    ///
    /// # Errors
    /// When the board cannot be read, here and below.
    fn column(&self, database: &Connection, name: Option<&str>) -> Result<Option<Swimlane>, ToolError>;

    /// `resolveTask`
    ///
    /// # Errors
    /// See [`ToolCommands::column`].
    fn task(&self, database: &Connection, reference: &str) -> Result<Option<Task>, ToolError>;

    /// `columnWithAgentState`
    fn column_with_agent_state(&self, column: &str, agent_state: Option<&str>) -> String;

    /// `localArtifactsMoveRefusal`
    fn local_artifacts_move_refusal(
        &self,
        project: ProjectContext,
        task: String,
    ) -> LocalBoxFuture<'static, Result<Option<String>, ToolError>>;

    /// `handleMoveTaskToProject`
    fn move_task_to_project(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        task: String,
        column: Option<String>,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>>;
}

/// Makes the contexts of the projects.
#[derive(Clone)]
pub struct ToolContexts {
    pub platform: Platform,
    pub projects: Arc<dyn Projects>,
    pub databases: Arc<Databases>,
    pub commands: Arc<dyn ToolCommands>,
    pub thread: AppThread,
}

impl ToolContexts {
    /// `buildCommandContextForProject`, or `None` when the project is gone.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn of(&self, project_id: &str) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        let project = self.projects.get(project_id)?;
        Ok(project.map(|project| self.of_project(project)))
    }

    /// The same for a project that was read already.
    #[must_use]
    pub fn of_project(&self, project: Project) -> Arc<dyn CommandContext> {
        Arc::new(ToolContext {
            contexts: self.clone(),
            project,
        })
    }
}

struct ToolContext {
    contexts: ToolContexts,
    project: Project,
}

impl ToolContext {
    fn read<Found>(
        &self,
        read: impl FnOnce(&Connection) -> Result<Found, ToolError>,
    ) -> Result<Found, ToolError> {
        let database = self.contexts.databases.project(&self.project.id);
        let database = database.map_err(RepositoryError::from)?;
        read(&database)
    }
}

impl CommandContext for ToolContext {
    fn run(&self, command: &str, params: Map<String, Value>, facts: CallFacts) -> Option<Answering> {
        if !self.contexts.commands.has(command) {
            return None;
        }
        let (commands, project) = (Arc::clone(&self.contexts.commands), self.project.clone());
        let command = command.to_owned();
        Some(self.contexts.thread.ask(move |app| {
            let project = ProjectContext::of_project(app.clone(), project);
            commands.run(project, command, params, facts)
        }))
    }

    fn with_database(&self, work: &mut dyn FnMut(&Connection)) -> Result<(), ToolError> {
        self.read(|database| {
            work(database);
            Ok(())
        })
    }

    fn column(&self, name: Option<&str>) -> Result<Option<Swimlane>, ToolError> {
        self.read(|database| self.contexts.commands.column(database, name))
    }

    fn task(&self, reference: &str) -> Result<Option<Task>, ToolError> {
        self.read(|database| self.contexts.commands.task(database, reference))
    }

    fn column_with_agent_state(&self, column: &str, agent_state: Option<&str>) -> String {
        self.contexts
            .commands
            .column_with_agent_state(column, agent_state)
    }

    fn local_artifacts_move_refusal(
        &self,
        task: &str,
    ) -> BoxFuture<'static, Result<Option<String>, ToolError>> {
        let (commands, project) = (Arc::clone(&self.contexts.commands), self.project.clone());
        let task = task.to_owned();
        self.contexts.thread.ask(move |app| {
            let project = ProjectContext::of_project(app.clone(), project);
            commands.local_artifacts_move_refusal(project, task)
        })
    }

    fn move_task_to_project(&self, task: &str, column: Option<&str>, target_project_id: &str) -> Answering {
        let target = match self.contexts.projects.get(target_project_id) {
            Ok(Some(target)) => target,
            Ok(None) => {
                let gone = format!("The project {target_project_id} is not there any more.");
                return Box::pin(async { Err(ToolError::refused(gone)) });
            }
            Err(error) => return Box::pin(async { Err(error.into()) }),
        };
        let (commands, source) = (Arc::clone(&self.contexts.commands), self.project.clone());
        let (task, column) = (task.to_owned(), column.map(str::to_owned));
        self.contexts.thread.ask(move |app| {
            let source = ProjectContext::of_project(app.clone(), source);
            let target = ProjectContext::of_project(app.clone(), target);
            commands.move_task_to_project(source, target, task, column)
        })
    }

    fn agent_paths(&self) -> AgentPaths {
        let remote = self.project.remote.as_ref().and_then(Option::as_ref);
        AgentPaths::for_project(&self.project.path, remote, self.contexts.platform)
    }
}
