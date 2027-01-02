//! A project as the server's tools ask for it.
//!
//! What has to answer at once reads the database on the caller's own thread. Only what answers later goes to the
//! app's thread, so no thread ever stands still for it.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_agent_commands::{
    COMMANDS, ColumnChoice, CommandError, column_with_agent_state, resolve_column, resolve_task,
};
use kangentic_agent_common::Platform;
use kangentic_agent_launch::running_work::{ApprovalDeed, OwnerApproval};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::board_changes::BoardAsked;
use kangentic_agent_mcp_http::request::context::{
    Answering, CallFacts, CommandContext, ProjectMove, ProjectMoveAsker,
};
use kangentic_app_traits::Projects;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_types::{Project, ProjectBoard, Swimlane, Task};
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

    /// The project a task is to go to.
    fn target_of(&self, asked: &ProjectMove) -> Result<Project, ToolError> {
        let id = &asked.target_project_id;
        self.contexts
            .projects
            .get(id)?
            .ok_or_else(|| ToolError::refused(format!("The project {id} is not there any more.")))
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

    fn board(&self, asked: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>> {
        let project = self.project.clone();
        self.contexts.thread.ask(move |app| {
            let project = ProjectContext::of_project(app.clone(), project);
            app.commands.find_board(project, asked)
        })
    }

    fn column(&self, board_id: &str, name: Option<&str>) -> Result<Option<Swimlane>, ToolError> {
        self.read(|database| {
            let choice = ColumnChoice::default();
            match resolve_column(database, &SystemStamps, board_id, name, choice) {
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

    fn describe_project_move(
        &self,
        asked: &ProjectMove,
        asker: ProjectMoveAsker,
    ) -> BoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>> {
        let target = match self.target_of(asked) {
            Ok(target) => target,
            Err(error) => return Box::pin(async { Err(error) }),
        };
        let (source, asked) = (self.project.clone(), asked.clone());
        self.contexts.thread.ask(move |app| {
            let source = ProjectContext::of_project(app.clone(), source);
            let target = ProjectContext::of_project(app.clone(), target);
            app.commands
                .describe_project_move(source, target, asked, asker)
        })
    }

    fn move_task_to_project(&self, asked: &ProjectMove, may_end_work: bool) -> Answering {
        let target = match self.target_of(asked) {
            Ok(target) => target,
            Err(error) => return Box::pin(async { Err(error) }),
        };
        let (source, asked) = (self.project.clone(), asked.clone());
        self.contexts.thread.ask(move |app| {
            let source = ProjectContext::of_project(app.clone(), source);
            let target = ProjectContext::of_project(app.clone(), target);
            app.commands
                .move_task_to_project(source, target, asked, may_end_work)
        })
    }

    fn deed_approval(
        &self,
        caller_session_id: &str,
        deed: &ApprovalDeed,
    ) -> BoxFuture<'static, Result<OwnerApproval, ToolError>> {
        let (session_id, deed) = (caller_session_id.to_owned(), deed.clone());
        self.contexts.thread.ask(move |app| {
            let approvals = Rc::clone(&app.approvals);
            Box::pin(async move { Ok(approvals.resolve_deed(&session_id, &deed).await) })
        })
    }

    fn agent_paths(&self) -> AgentPaths {
        let remote = self.project.remote.as_ref().and_then(Option::as_ref);
        AgentPaths::for_project(&self.project.path, remote, self.contexts.platform)
    }
}
