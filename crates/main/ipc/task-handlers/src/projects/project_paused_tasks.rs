//! `project-paused-tasks.ts`: tells the main window which cards are paused, of every project.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kangentic_config::databases::Databases;
use kangentic_config::paused_tasks::PausedTasks;
use kangentic_shared_types::PausedTasksByProject;

use crate::app::{HANDLER_STEP, MainWindow, Reports, Sessions, Timers};

/// `PAUSED_TASKS_PUSH_DEBOUNCE_MS`
pub const PAUSED_TASKS_PUSH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct PausedTaskParts {
    pub databases: Arc<Databases>,
    pub sessions: Rc<dyn Sessions>,
    pub window: Rc<dyn MainWindow>,
    /// Sends `IPC.PROJECT_PAUSED_TASKS_CHANGED` to the main window.
    pub send: Rc<dyn Fn(&PausedTasksByProject)>,
    pub timers: Rc<Timers>,
    pub reports: Rc<dyn Reports>,
}

struct Shared {
    parts: PausedTaskParts,
    tracker: RefCell<PausedTasks>,
    /// The projects of the last answer in their order, which counts too.
    last_sent: RefCell<Option<PausedTasksByProject>>,
    is_push_due: Cell<bool>,
}

/// `registerProjectPausedTasksHandlers`. A clone is the same one.
#[derive(Clone)]
pub struct PausedTaskMessages(Rc<Shared>);

impl PausedTaskMessages {
    #[must_use]
    pub fn new(parts: PausedTaskParts) -> Self {
        Self(Rc::new(Shared {
            parts,
            tracker: RefCell::default(),
            last_sent: RefCell::default(),
            is_push_due: Cell::default(),
        }))
    }

    /// `IPC.PROJECT_PAUSED_TASKS`
    #[must_use]
    pub fn paused_tasks(&self) -> PausedTasksByProject {
        let paused = self.0.current();
        self.0.last_sent.replace(Some(paused.clone()));
        paused
    }

    /// The app calls this for `session-changed`, `session-removed` and `exit` of the session manager.
    pub fn sessions_changed(&self) {
        if self.0.is_push_due.replace(true) {
            return;
        }
        let shared = Rc::clone(&self.0);
        let timers = &self.0.parts.timers;
        timers.after(PAUSED_TASKS_PUSH_DEBOUNCE, move || shared.push());
    }

    /// The app calls this for `boardEvents.onBoardChanged`.
    pub fn board_changed(&self) {
        self.0.tracker.borrow_mut().mark_board_changed();
        self.sessions_changed();
    }
}

impl Shared {
    fn current(&self) -> PausedTasksByProject {
        let sessions = self.parts.sessions.list();
        let mut tracker = self.tracker.borrow_mut();
        let paused = tracker.current(&self.parts.databases, &sessions, |error| {
            let tags = [("area", "projects"), ("step", "paused_tasks_read")];
            self.parts.reports.report(HANDLER_STEP, error, &tags, &[]);
            tracing::error!("[paused-tasks] Failed to read a project's paused cards: {error}");
        });
        paused.clone()
    }

    fn push(&self) {
        self.is_push_due.set(false);
        if self.parts.window.is_destroyed() {
            return;
        }
        let paused = self.current();
        let is_sent = self
            .last_sent
            .borrow()
            .as_ref()
            .is_some_and(|sent| sent.iter().eq(&paused));
        if !is_sent {
            self.last_sent.replace(Some(paused.clone()));
            (self.parts.send)(&paused);
        }
    }
}

impl fmt::Debug for PausedTaskParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PausedTaskParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PausedTaskMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PausedTaskMessages")
            .finish_non_exhaustive()
    }
}
