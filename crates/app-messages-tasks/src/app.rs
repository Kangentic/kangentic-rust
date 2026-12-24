//! What this crate asks of the rest of the app. What `kangentic-app-services` and the crates below it already ask
//! of the same parts is taken from there, so this is the one place that names it.

pub use kangentic_activity_tracking::Timers;
pub use kangentic_app_services::app::{
    AppState, Failure, FixedTags, HANDLER_STEP, MainWindow, McpConnection, OpenProject, Reports,
    SessionPathContext, Sessions, ToolServer,
};
pub use kangentic_app_services::project_repos::{ProjectContext, ProjectRepos, Repos};
pub use kangentic_app_services::task_write_announce::{SenderPage, TaskBoardChange, TaskWriteAnnouncer};
pub use kangentic_workflow_core::agent_app::{Background, Settings};
