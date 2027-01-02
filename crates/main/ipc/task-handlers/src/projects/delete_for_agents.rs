//! What the app knows of a project that an agent wants to delete. The checks themselves are in
//! `kangentic_agent_mcp_http::request::delete_project`.

use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::request::delete_project::{ProjectContents, ProjectDeleteFacts};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::databases::{DatabaseConnection, Databases};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    BacklogRepository, BoardRepository, RepositoryError, TaskRepository,
};
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::removal::project_checkouts::ProjectCheckout;
use kangentic_git_worktrees::removal::project_ownership::ProjectDatabase;
use kangentic_ipc_task_lifecycle::projects::project_list_changed::notify_project_list_changed;
use kangentic_shared_types::{Project, Task};
use kangentic_workflows::Workflows;

use super::ProjectMessages;
use super::passes_in_app::database_path;

/// The real [`ProjectDeleteFacts`].
pub struct AppProjectDeletes {
    pub messages: ProjectMessages,
    pub databases: Arc<Databases>,
    pub worktrees: Worktrees,
    pub workflows: Rc<Workflows>,
    /// A failure as the agent and the reports read it.
    pub caught: fn(&(dyn Error + 'static)) -> Caught,
}

impl AppProjectDeletes {
    #[track_caller]
    fn failed(&self, error: &(dyn Error + 'static)) -> ToolError {
        ToolError((self.caught)(error))
    }

    fn read<T>(
        &self,
        project_id: &str,
        read: impl FnOnce(&DatabaseConnection) -> Result<T, RepositoryError>,
    ) -> Result<T, ToolError> {
        let database = self.databases.project(project_id);
        let read = database
            .map_err(RepositoryError::from)
            .and_then(|database| read(&database));
        read.map_err(|error| self.failed(&error))
    }
}

/// Those in Done too.
fn all_tasks(database: &DatabaseConnection) -> Result<Vec<Task>, RepositoryError> {
    let tasks = TaskRepository::new(database, &SystemStamps);
    let mut all = tasks.list(None)?;
    all.append(&mut tasks.list_archived()?);
    Ok(all)
}

impl ProjectDeleteFacts for AppProjectDeletes {
    fn project(&self, project_id: &str) -> Result<Option<Project>, ToolError> {
        let project = self.messages.parts.rows.get(project_id);
        project.map_err(|error| self.failed(&error))
    }

    fn project_of_session(&self, session_id: &str) -> Option<String> {
        self.messages.parts.sessions.project_id_of(session_id)
    }

    fn is_folder_of_another_install<'a>(
        &'a self,
        project: &'a Project,
    ) -> LocalBoxFuture<'a, Result<bool, ToolError>> {
        let database = ProjectDatabase::new(Arc::clone(&self.databases), &*project.id);
        let path = database_path(&self.databases, &project.id);
        Box::pin(async move {
            let asked = self
                .worktrees
                .is_folder_of_another_install(&project.path, &path, Arc::new(database))
                .await;
            asked.map_err(|error| self.failed(&*error))
        })
    }

    fn worktrees_of_tasks(&self, project_id: &str) -> Result<Vec<String>, ToolError> {
        let tasks = self.read(project_id, all_tasks)?.into_iter();
        let worktrees = tasks.filter_map(|task| task.worktree_path);
        Ok(worktrees.filter(|path| !path.is_empty()).collect())
    }

    fn checkouts<'a>(
        &'a self,
        project: &'a Project,
        of_tasks: Vec<String>,
    ) -> LocalBoxFuture<'a, Result<Vec<ProjectCheckout>, ToolError>> {
        Box::pin(async move {
            let found = self.worktrees.project_checkouts(&project.path, of_tasks);
            found.await.map_err(|error| self.failed(&error))
        })
    }

    fn is_open(&self, project_id: &str) -> bool {
        self.messages.parts.shown.id().as_deref() == Some(project_id)
    }

    fn is_busy(&self, project_id: &str) -> bool {
        let sessions = &self.messages.parts.sessions;
        sessions.has_live_or_starting_in_project(project_id)
    }

    fn unfinished_workflows(&self, project_id: &str) -> Result<Vec<String>, ToolError> {
        let workflows = self.workflows.unfinished_workflows_using(project_id);
        workflows.map_err(|error| self.failed(&error))
    }

    fn contents(&self, project_id: &str) -> Result<ProjectContents, ToolError> {
        self.read(project_id, |database| {
            let boards = BoardRepository::new(database, &SystemStamps).list()?;
            let backlog = BacklogRepository::new(database, &SystemStamps).list()?;
            Ok(ProjectContents {
                board_ids: boards.into_iter().map(|board| board.id).collect(),
                task_ids: all_tasks(database)?
                    .into_iter()
                    .map(|task| task.id)
                    .collect(),
                backlog_ids: backlog.into_iter().map(|item| item.id).collect(),
            })
        })
    }

    fn delete<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, ToolError>> {
        let window = Rc::clone(&self.messages.parts.window);
        // The left panel asked for its own deletes. Of this one it has to be told.
        let tell = move || notify_project_list_changed(&*window);
        Box::pin(async move {
            let deleted = self
                .messages
                .delete_and_tell(project_id, tell.clone())
                .await;
            match deleted {
                Ok(deleted) => Ok(deleted.folder_left.map(|left| left.path)),
                Err(error) => {
                    // What it did until then may have taken the project out of the list.
                    tell();
                    Err(self.failed(&*error))
                }
            }
        })
    }
}

impl fmt::Debug for AppProjectDeletes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppProjectDeletes")
            .finish_non_exhaustive()
    }
}
