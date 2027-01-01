//! What this crate asks of the rest of the app. What `kangentic-ipc-task-lifecycle` and the crates below it already ask
//! of the same parts is taken from there, so this is the one place that names it.

use futures_util::StreamExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use futures_util::stream::FuturesUnordered;
pub use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ReportLevel, is_environment_failure};
use kangentic_database::is_statement_defect;
use kangentic_error_reporting::handled_error_copy::error_code_of;
pub use kangentic_ipc_task_lifecycle::app::{
    AppState, Failure, FixedTags, HANDLER_STEP, MainWindow, McpConnection, OpenProject, Reports,
    SessionPathContext, Sessions, ToolServer,
};
// The stand-ins of a start, which the tests take from `kangentic-ipc-task-lifecycle`, name these here.
#[cfg(test)]
pub(crate) use kangentic_ipc_task_lifecycle::app::{Agents, BackgroundStopper, ServiceAgent};
pub use kangentic_ipc_task_lifecycle::projects::project_repos::{
    ProjectContext, ProjectRepos, Repos,
};
pub use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_shared_types::{Project, Session, SuspendedBy, Task};
pub use kangentic_transition_engine::main_thread::MainThread;
use kangentic_transition_engine::spawn::spawn_preamble::SpawnPreambleProjectDefaults;
use kangentic_workflows::WorkflowError;
pub use kangentic_workflows::agent::agent_app::{Background, Settings};
pub use kangentic_workflows::service::service_app::{Held, PauseOutcome};

/// `if (value)`, for a text: one that is there and not empty.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// How much a write in the background matters that failed. Nobody sees one that the machine refused, and the next one writes the
/// same. Wrong SQL is refused each time.
pub(crate) fn level_of_background_write(error: &Caught) -> ReportLevel {
    let is_ours = error_code_of(error.error()).is_some_and(is_statement_defect);
    if is_environment_failure(error) && !is_ours {
        ReportLevel::Warning
    } else {
        ReportLevel::Error
    }
}

/// What a project gives its agents, as a start reads it.
pub(crate) fn defaults_of(project: &Project) -> SpawnPreambleProjectDefaults {
    SpawnPreambleProjectDefaults {
        default_agent: Some(project.default_agent.clone()),
        default_model: project.default_model.clone(),
        default_effort: project.default_effort.clone(),
    }
}

/// `Promise.all`, for work that gives nothing: the first failure is the answer, and the others go on without it.
pub(crate) async fn all_ended(
    background: &dyn Background,
    work: Vec<LocalBoxFuture<'static, Result<(), Failure>>>,
) -> Result<(), Failure> {
    let mut left: FuturesUnordered<_> = work.into_iter().collect();
    while let Some(ended) = left.next().await {
        if ended.is_err() {
            background.spawn(Box::pin(left.for_each(|_| ready(()))));
            return ended;
        }
    }
    Ok(())
}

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

    /// Ends the shells of the project that no session has yet, and waits until they are gone. 0.74.0 has none.
    fn end_ready_shells(&self, project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;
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
    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure>;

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

/// Something that happened to a page that sends messages. The original listens for it on the page's `webContents`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageEvent {
    /// `did-start-navigation`
    StartedNavigation {
        is_main_frame: bool,
        is_same_document: bool,
    },
    /// `did-navigate`: the new document has taken the place of the old one.
    Navigated,
    /// `render-process-gone`
    RendererGone,
    /// `destroyed`
    Destroyed,
}

impl PageEvent {
    /// Whether the page that was there is about to go, or went. A new document counts from its start on.
    pub(crate) const fn ends_page(self) -> bool {
        match self {
            Self::StartedNavigation {
                is_main_frame,
                is_same_document,
            } => is_main_frame && !is_same_document,
            Self::Navigated => false,
            Self::RendererGone | Self::Destroyed => true,
        }
    }
}

/// The app's main window, when something brings it forward.
pub trait RaisedWindow: MainWindow {
    /// `__KANGENTIC_DEV__ && previewStaysInBackground()`
    fn stays_in_background(&self) -> bool;

    fn is_minimized(&self) -> bool;

    fn restore(&self);

    fn focus(&self);
}

/// Shows a window that is there, unless it stays in the background.
pub(crate) fn raise(window: &dyn RaisedWindow) {
    if window.stays_in_background() {
        return;
    }
    if window.is_minimized() {
        window.restore();
    }
    window.focus();
}
