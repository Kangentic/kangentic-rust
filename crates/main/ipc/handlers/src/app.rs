//! What this crate asks of the rest of the app. What `kangentic-ipc-task-lifecycle` and the crates below it already ask
//! of the same parts is taken from there, so this is the one place that names it.

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
pub use kangentic_activity_tracking::Timers;
pub use kangentic_ipc_task_lifecycle::app::{
    AppState, Failure, FixedTags, HANDLER_STEP, MainWindow, OpenProject, Reports,
    SessionPathContext, Sessions,
};
use kangentic_ipc_task_lifecycle::projects::project_repos::{ProjectRepos, Repos};
use kangentic_pty_sessions::events::Events;
use kangentic_pty_sessions::manager::CommandSettings;
use kangentic_shared_types::{ActivityReason, ActivityState, Session, SuspendedBy};
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_workflows::WorkflowError;
pub use kangentic_workflows::agent::agent_app::Background;
use serde_json::Value;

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

/// `sessionManager`, for what tells the user that an agent waits.
pub trait WatchedSessions: Sessions {
    fn events(&self) -> &Events;

    /// `getActivityCache`
    fn activity(&self) -> IndexMap<String, ActivityState>;

    /// `getActivityReason`
    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;
}

/// `sessionManager`, for what pauses a task's agent and brings it back.
pub trait RestartedSessions: Sessions + EffortReports {
    /// `findLiveSessionByTaskId`
    fn live_of_task(&self, task_id: &str) -> Option<Session>;

    /// `suspend(sessionId, { suspendedBy })`. It begins with this call.
    fn suspend(
        &self,
        session_id: &str,
        suspended_by: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `holdColumnSlot`: keeps the task's place in its column. The answer gives the place up.
    fn hold_column_slot(&self, project_id: &str, task_id: &str) -> Box<dyn FnOnce()>;

    /// `markIdleAuthoritative`: the agent does nothing, whatever its status line says next.
    fn mark_idle_authoritative(&self, session_id: &str);

    /// `rebuildQueuedCommand`: whether the start waits and has the new command.
    fn rebuild_queued_command(&self, session_id: &str, settings: &CommandSettings) -> bool;

    /// `drainQueue`: something that held a start back is gone.
    fn drain_queue(&self);
}

/// `broadcast(mainWindow, ...)` of `window-broadcast.ts`: tells the main window, and every other window that shows
/// what the message is about.
pub trait Windows {
    fn broadcast(&self, channel: &str, values: &[Value]);
}
