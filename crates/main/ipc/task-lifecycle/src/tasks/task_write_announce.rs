//! `task-write-announce.ts`: tells the rest of the app that a window changed a task.

use std::fmt;
use std::rc::Rc;

use kangentic_protocol::events::event::BoardChange;

use crate::app::{AppState, Failure, HANDLER_STEP, MainWindow, Reports};

/// What changed on a board, for whoever listens to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskBoardChange {
    pub change: BoardChange,
    pub ids: Vec<String>,
}

/// `boardEvents`
pub trait BoardEvents {
    /// `emitBoardChanged`
    ///
    /// # Errors
    /// When a listener failed.
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> Result<(), Failure>;
}

/// The page that asked for the write: `event.sender`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SenderPage {
    pub id: u32,
    pub is_destroyed: bool,
}

#[derive(Clone)]
pub struct TaskWriteAnnouncer {
    pub window: Rc<dyn MainWindow>,
    pub board_events: Rc<dyn BoardEvents>,
    pub app: Rc<dyn AppState>,
    pub reports: Rc<dyn Reports>,
}

impl TaskWriteAnnouncer {
    /// `announceTaskWrite`. It never fails, because a write is over by then.
    pub fn task_write(
        &self,
        sender: Option<SenderPage>,
        project_id: Option<&str>,
        change: Option<&TaskBoardChange>,
    ) {
        if let Some(change) = change {
            self.board_change(project_id, change);
        }
        self.to_main_window(sender, project_id);
    }

    fn while_running<'a>(&self, project_id: Option<&'a str>) -> Option<&'a str> {
        project_id.filter(|id| !id.is_empty() && !self.app.is_shutting_down())
    }

    /// `announceTaskBoardChange`
    pub fn board_change(&self, project_id: Option<&str>, change: &TaskBoardChange) {
        let Some(project_id) = self.while_running(project_id) else {
            return;
        };
        if let Err(error) = self.board_events.board_changed(project_id, change) {
            let tags = [("area", "announce"), ("step", "board_listener")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!(
                "[task-write-announce] A board-changed listener threw on a task write: {error}"
            );
        }
    }

    /// `announceToMainWindow`: only of a write that another window made.
    pub fn to_main_window(&self, sender: Option<SenderPage>, project_id: Option<&str>) {
        let Some(sender) = sender else { return };
        let Some(project_id) = self.while_running(project_id) else {
            return;
        };
        let is_own_write = || !sender.is_destroyed && sender.id == self.window.page_id();
        if self.window.is_destroyed() || is_own_write() {
            return;
        }
        self.reload_in_main_window(project_id);
    }

    /// Has the main window read a project again, for a write that it did not make or cannot have shown.
    pub fn reload_in_main_window(&self, project_id: &str) {
        if self.app.is_shutting_down() || self.window.is_destroyed() {
            return;
        }
        if let Err(error) = self.window.task_changed_in_other_window(project_id) {
            let tags = [("area", "announce"), ("step", "renderer_send")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!(
                "[task-write-announce] Could not tell the main window about a task write: {error}"
            );
        }
    }
}

impl fmt::Debug for TaskWriteAnnouncer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskWriteAnnouncer")
            .finish_non_exhaustive()
    }
}

/// `ANNOUNCED_TASK_WRITE_CHANNELS`: the messages whose handler announces its write, by their names in `IPC`.
pub const ANNOUNCED_TASK_WRITE_CHANNELS: [&str; 16] = [
    "TASK_CREATE",
    "TASK_UPDATE",
    "TASK_DELETE",
    "TASK_MOVE",
    "TASK_UNARCHIVE",
    "TASK_BULK_DELETE",
    "TASK_BULK_UNARCHIVE",
    "TASK_SWITCH_BRANCH",
    "TASK_UPDATE_FROM_BASE",
    "TASK_SET_RUNTIME_OVERRIDE",
    "TASK_RESOLVE_PR",
    "BACKLOG_DEMOTE",
    "GIT_COMMIT",
    "GIT_PUSH",
    "GIT_PULL_PULL_REQUEST",
    "GIT_CREATE_PULL_REQUEST",
];
