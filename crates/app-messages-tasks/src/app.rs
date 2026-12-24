//! What this crate asks of the rest of the app. What `kangentic-app-services` and the crates below it already ask
//! of the same parts is taken from there, so this is the one place that names it.

use futures_util::future::LocalBoxFuture;
pub use kangentic_activity_tracking::Timers;
pub use kangentic_app_services::app::{
    AppState, Failure, FixedTags, HANDLER_STEP, MainWindow, McpConnection, OpenProject, Reports,
    SessionPathContext, Sessions, ToolServer,
};
pub use kangentic_app_services::project_repos::{ProjectContext, ProjectRepos, Repos};
pub use kangentic_app_services::task_write_announce::{SenderPage, TaskBoardChange, TaskWriteAnnouncer};
use kangentic_shared_types::{Session, SuspendedBy, Task};
pub use kangentic_transitions::main_thread::MainThread;
pub use kangentic_workflow_core::agent_app::{Background, Settings};
pub use kangentic_workflow_core::service_app::{Held, PauseOutcome};

/// What this crate asks of `sessionManager` beside [`Sessions`].
pub trait SessionManager: Sessions {
    /// `getSessionProjectId`
    fn project_id_of(&self, session_id: &str) -> Option<String>;

    /// `suspend(sessionId, { suspendedBy })`
    fn suspend(
        &self,
        session_id: &str,
        suspended_by: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `kill`
    ///
    /// # Errors
    /// When the terminal cannot be ended.
    fn kill(&self, session_id: &str) -> Result<(), Failure>;

    /// `awaitExit`: until the process is gone. It listens from this call on.
    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// A task's own session: `task-lifecycle-lock.ts` and `session-reconcile.ts`.
pub trait TaskSessions {
    /// `withTaskLock`: nothing else changes the task's session while the answer is held. The place in line is
    /// taken by this call, and not by the first poll.
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, Held>;

    /// `reconcileTaskSessionRef`: the task as it is now, and its live session.
    ///
    /// # Errors
    /// A refusal when there is no such task. Otherwise why its project cannot be read.
    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<(Task, Option<Session>), Failure>;

    /// `applySuspendDbWrites`. The caller holds the task's lock.
    ///
    /// # Errors
    /// When the project's database cannot be read or written.
    fn write_suspend(
        &self,
        project_id: &str,
        task_id: &str,
        suspended_by: SuspendedBy,
    ) -> Result<(), Failure>;
}
