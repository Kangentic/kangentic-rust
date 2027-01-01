//! A project as the server's tools ask for it.
//!
//! What has to answer at once reads the database on the caller's own thread. Only what answers later goes to the
//! app's thread, so no thread ever stands still for it.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_agent_commands::{
    COMMANDS, ColumnChoice, CommandError, column_with_agent_state, resolve_column, resolve_task,
};
use kangentic_agent_common::Platform;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::context::{Answering, CallFacts, CommandContext};
use kangentic_app_traits::Projects;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{RepositoryError, SwimlaneRepository, TaskRepository};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_types::{Project, Swimlane, Task};
use rusqlite::Connection;
use serde_json::{Map, Value};

use super::ProjectContext;
use super::app_thread::AppThread;
use super::failures::tool_error;

/// Makes the contexts of the projects.
#[derive(Clone)]
pub struct ToolContexts {
    pub platform: Platform,
    pub projects: Arc<dyn Projects>,
    pub databases: Arc<Databases>,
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

/// The state an answer of the commands has a word for.
fn agent_state_of(name: &str) -> Option<TaskAgentState> {
    Some(match name {
        "running" => TaskAgentState::Running,
        "starting" => TaskAgentState::Starting,
        "queued" => TaskAgentState::Queued,
        "suspended" => TaskAgentState::Suspended,
        "none" => TaskAgentState::None,
        _ => return None,
    })
}

impl CommandContext for ToolContext {
    fn run(
        &self,
        command: &str,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> Option<Answering> {
        if !COMMANDS.contains(&command) {
            return None;
        }
        let (project, command) = (self.project.clone(), command.to_owned());
        Some(self.contexts.thread.ask(move |app| {
            let project = ProjectContext::of_project(app.clone(), project);
            app.commands.run(project, command, params, facts)
        }))
    }

    fn with_database(&self, work: &mut dyn FnMut(&Connection)) -> Result<(), ToolError> {
        self.read(|database| {
            work(database);
            Ok(())
        })
    }

    fn column(&self, name: Option<&str>) -> Result<Option<Swimlane>, ToolError> {
        self.read(|database| {
            let columns = SwimlaneRepository::new(database, &SystemStamps);
            match resolve_column(&columns, name, ColumnChoice::default()) {
                Ok(found) => Ok(Some(found.swimlane)),
                Err(CommandError::Declined(_)) => Ok(None),
                Err(error) => Err(tool_error(&error)),
            }
        })
    }

    fn task(&self, reference: &str) -> Result<Option<Task>, ToolError> {
        self.read(|database| {
            Ok(resolve_task(
                &TaskRepository::new(database, &SystemStamps),
                reference,
            )?)
        })
    }

    fn column_with_agent_state(&self, column: &str, agent_state: Option<&str>) -> String {
        column_with_agent_state(column, agent_state.and_then(agent_state_of))
    }

    fn local_artifacts_move_refusal(
        &self,
        task: &str,
    ) -> BoxFuture<'static, Result<Option<String>, ToolError>> {
        let (project, task) = (self.project.clone(), task.to_owned());
        self.contexts.thread.ask(move |app| {
            let project = ProjectContext::of_project(app.clone(), project);
            app.commands.local_artifacts_move_refusal(project, task)
        })
    }

    fn move_task_to_project(
        &self,
        task: &str,
        column: Option<&str>,
        target_project_id: &str,
    ) -> Answering {
        let target = match self.contexts.projects.get(target_project_id) {
            Ok(Some(target)) => target,
            Ok(None) => {
                let gone = format!("The project {target_project_id} is not there any more.");
                return Box::pin(async { Err(ToolError::refused(gone)) });
            }
            Err(error) => return Box::pin(async { Err(error.into()) }),
        };
        let source = self.project.clone();
        let (task, column) = (task.to_owned(), column.map(str::to_owned));
        self.contexts.thread.ask(move |app| {
            let source = ProjectContext::of_project(app.clone(), source);
            let target = ProjectContext::of_project(app.clone(), target);
            app.commands
                .move_task_to_project(source, target, task, column)
        })
    }

    fn agent_paths(&self) -> AgentPaths {
        let remote = self.project.remote.as_ref().and_then(Option::as_ref);
        AgentPaths::for_project(&self.project.path, remote, self.contexts.platform)
    }
}
