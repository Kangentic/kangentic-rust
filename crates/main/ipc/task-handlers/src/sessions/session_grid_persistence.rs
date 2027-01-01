//! Keeps the size of each terminal, for when its session comes back.
//!
//! A write that finds the database busy is tried once more a little later, and is reported only when that fails too.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::TimerId;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_automations::app::ErrorFacts;
use kangentic_database::is_busy_below;
use kangentic_db_repositories::{SessionRepository, TerminalGrid, WorkflowRepository};
use kangentic_shared_domain::sessions::{is_command_terminal_session, is_shell_pane_session};
use kangentic_shared_types::PtyResizeOrigin;
use rusqlite::Connection;

use crate::app::{
    AppState, Background, Failure, HANDLER_STEP, ProjectRepos, Reports, SessionManager, Timers,
    level_of_background_write,
};

/// How long after a busy database the size is written once more.
pub const BUSY_RETRY: Duration = Duration::from_millis(750);

/// How long that second try waits for the lock. The first one has held the thread of every message for as long as a connection
/// waits, so this is only long enough for an ordinary write of another program.
pub const RETRY_LOCK_WAIT: Duration = Duration::from_millis(100);

/// `commandTerminalHistory.recordGrid`
pub type RecordGrid = Rc<dyn Fn(&str, TerminalGrid)>;

/// What [`TerminalGrids`] works with.
#[derive(Clone)]
pub struct TerminalGridParts {
    pub app: Rc<dyn AppState>,
    pub sessions: Rc<dyn SessionManager>,
    pub repos: ProjectRepos,
    pub record_command_terminal: RecordGrid,
    pub reports: Rc<dyn Reports>,
    pub facts: Rc<dyn ErrorFacts>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
}

/// A write that has not run yet.
enum Pending {
    /// Of a terminal that just started, by its number.
    Deferred(u64),
    /// Of one that found the database busy.
    Retry(TimerId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Try {
    First,
    Second,
}

/// Which row a size is for, and the size.
#[derive(Clone)]
struct Size {
    project_id: String,
    session_id: String,
    grid: TerminalGrid,
}

struct Shared {
    parts: TerminalGridParts,
    /// One for each session at most. A newer size takes it out, because the size it has is older.
    pending: RefCell<HashMap<String, Pending>>,
    count: Cell<u64>,
}

/// A clone is the same one.
#[derive(Clone)]
pub struct TerminalGrids(Rc<Shared>);

impl TerminalGrids {
    #[must_use]
    pub fn new(parts: TerminalGridParts) -> Self {
        Self(Rc::new(Shared {
            parts,
            pending: RefCell::default(),
            count: Cell::default(),
        }))
    }

    /// `persistPtyGrid`. A terminal that just started has no row yet, so its size is written a little later. What a
    /// phone asked for is not kept. The size of a Command Terminal is not tried again, because its history reports its own
    /// failures.
    pub fn persist(&self, session_id: &str, grid: TerminalGrid, origin: PtyResizeOrigin) {
        let shared = &self.0;
        if origin == PtyResizeOrigin::Mobile || shared.parts.app.is_shutting_down() {
            return;
        }
        let project_id = shared.parts.sessions.project_id_of(session_id);
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return;
        };
        let older = shared.pending.borrow_mut().remove(session_id);
        if let Some(Pending::Retry(timer)) = older {
            shared.parts.timers.clear(timer);
        }
        let size = Size {
            project_id,
            session_id: session_id.to_owned(),
            grid,
        };
        if origin != PtyResizeOrigin::Spawn {
            shared.write(size, Try::First);
            return;
        }
        let number = shared.count.get() + 1;
        shared.count.set(number);
        shared
            .pending
            .borrow_mut()
            .insert(session_id.to_owned(), Pending::Deferred(number));
        let waiting = Rc::clone(shared);
        shared.parts.background.spawn(Box::pin(async move {
            let is_wanted = matches!(
                waiting.pending.borrow().get(&size.session_id),
                Some(Pending::Deferred(wanted)) if *wanted == number
            );
            if is_wanted {
                waiting.pending.borrow_mut().remove(&size.session_id);
                waiting.write(size, Try::First);
            }
        }));
    }
}

impl Shared {
    fn write(self: &Rc<Self>, size: Size, number: Try) {
        if self.parts.app.is_shutting_down() {
            return;
        }
        let Err(error) = self.try_write(&size, number) else {
            return;
        };
        if number == Try::First && is_busy_below(&*error) {
            self.write_later(size);
            return;
        }
        let tags = [("area", "session_metrics"), ("step", "pty_grid_write")];
        let reports = &self.parts.reports;
        match level_of_background_write(&self.parts.facts.caught(&*error)) {
            ReportLevel::Warning => reports.report_warning(HANDLER_STEP, &*error, &tags, &[]),
            ReportLevel::Error => reports.report(HANDLER_STEP, &*error, &tags, &[]),
        }
    }

    fn write_later(self: &Rc<Self>, size: Size) {
        let (waiting, session_id) = (Rc::clone(self), size.session_id.clone());
        let timer = self.parts.timers.after(BUSY_RETRY, move || {
            waiting.pending.borrow_mut().remove(&size.session_id);
            waiting.write(size, Try::Second);
        });
        let mut pending = self.pending.borrow_mut();
        pending.insert(session_id, Pending::Retry(timer));
    }

    fn try_write(&self, size: &Size, number: Try) -> Result<(), Failure> {
        let open = self.parts.repos.databases.open(&size.project_id);
        let Some(database) = open else {
            return Ok(());
        };
        match number {
            Try::First => self.write_to(&database, size),
            Try::Second => with_short_wait(&database, || self.write_to(&database, size)),
        }
    }

    fn write_to(&self, database: &Connection, size: &Size) -> Result<(), Failure> {
        let (repos, session_id, grid) = (&self.parts.repos, size.session_id.as_str(), size.grid);
        let session = self.parts.sessions.get(session_id);
        let workflow_id = session
            .as_ref()
            .and_then(|session| session.workflow_id.clone());
        if let Some(workflow_id) = workflow_id.flatten().filter(|id| !id.is_empty()) {
            let workflows = WorkflowRepository::new(database, &*repos.stamps, &*repos.failure_log);
            workflows.set_agent_grid(&workflow_id, grid)?;
        } else if session.as_ref().is_some_and(is_command_terminal_session) {
            (self.parts.record_command_terminal)(session_id, grid);
        } else if !session.as_ref().is_some_and(is_shell_pane_session) {
            SessionRepository::new(database, &*repos.stamps).update_pty_grid(session_id, grid)?;
        }
        Ok(())
    }
}

/// Waits only [`RETRY_LOCK_WAIT`] for a lock. Every other write has the same connection, so it gets its own wait back, also after
/// a failure.
fn with_short_wait(
    database: &Connection,
    write: impl FnOnce() -> Result<(), Failure>,
) -> Result<(), Failure> {
    let usual: u32 = database.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
    database.busy_timeout(RETRY_LOCK_WAIT)?;
    let written = write();
    database.busy_timeout(Duration::from_millis(usual.into()))?;
    written
}

impl fmt::Debug for TerminalGridParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalGridParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for TerminalGrids {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalGrids")
            .finish_non_exhaustive()
    }
}
