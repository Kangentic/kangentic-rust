//! What this crate asks of the rest of the app. What `kangentic-ipc-task-lifecycle` and the crates below it already ask
//! of the same parts is taken from there, so this is the one place that names it.

pub use kangentic_ipc_task_lifecycle::app::{
    AppState, Failure, FixedTags, HANDLER_STEP, MainWindow, OpenProject, Reports,
    SessionPathContext, Sessions, TaskLocks,
};
pub use kangentic_ipc_task_lifecycle::projects::project_repos::{
    ProjectContext, ProjectRepos, Repos,
};
pub use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_workflows::WorkflowError;
pub use kangentic_workflows::agent::agent_app::Background;

/// The tables that the original keeps from before a wait.
pub(crate) trait KeptRepos {
    /// A project that was removed meanwhile has no tables any more. [`ProjectRepos::of`] would make it a new
    /// database.
    ///
    /// # Errors
    /// When the project's database was closed since.
    fn kept(&self, project_id: &str) -> Result<Repos<'_>, Failure>;
}

impl KeptRepos for ProjectRepos {
    fn kept(&self, project_id: &str) -> Result<Repos<'_>, Failure> {
        if self.databases.open(project_id).is_none() {
            return Err(WorkflowError::DatabaseClosed.into());
        }
        self.of(Some(project_id))
    }
}
