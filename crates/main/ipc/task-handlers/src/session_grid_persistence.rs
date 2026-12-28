//! `session-grid-persistence.ts`: keeps the size of each terminal, for when its session comes back.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use kangentic_db_repositories::{SessionRepository, TerminalGrid, WorkflowRepository};
use kangentic_shared_domain::sessions::{is_command_terminal_session, is_shell_pane_session};
use kangentic_shared_types::PtyResizeOrigin;

use crate::app::{
    AppState, Background, Failure, HANDLER_STEP, ProjectRepos, Reports, SessionManager,
};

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
    pub background: Rc<dyn Background>,
}

struct Shared {
    parts: TerminalGridParts,
    /// The write each session still waits for since its start.
    pending: RefCell<HashMap<String, u64>>,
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
    /// phone asked for is not kept.
    pub fn persist(&self, session_id: &str, grid: TerminalGrid, origin: PtyResizeOrigin) {
        let shared = &self.0;
        if origin == PtyResizeOrigin::Mobile || shared.parts.app.is_shutting_down() {
            return;
        }
        let project_id = shared.parts.sessions.project_id_of(session_id);
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return;
        };
        shared.pending.borrow_mut().remove(session_id);
        if origin != PtyResizeOrigin::Spawn {
            shared.write(&project_id, session_id, grid);
            return;
        }
        let number = shared.count.get() + 1;
        shared.count.set(number);
        shared
            .pending
            .borrow_mut()
            .insert(session_id.to_owned(), number);
        let (waiting, session_id) = (Rc::clone(shared), session_id.to_owned());
        shared.parts.background.spawn(Box::pin(async move {
            let is_wanted = waiting.pending.borrow().get(&session_id) == Some(&number);
            if is_wanted {
                waiting.pending.borrow_mut().remove(&session_id);
                waiting.write(&project_id, &session_id, grid);
            }
        }));
    }
}

impl Shared {
    fn write(&self, project_id: &str, session_id: &str, grid: TerminalGrid) {
        if self.parts.app.is_shutting_down() {
            return;
        }
        if let Err(error) = self.try_write(project_id, session_id, grid) {
            let tags = [("area", "session_metrics"), ("step", "pty_grid_write")];
            self.parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
        }
    }

    fn try_write(
        &self,
        project_id: &str,
        session_id: &str,
        grid: TerminalGrid,
    ) -> Result<(), Failure> {
        let repos = &self.parts.repos;
        let Some(database) = repos.databases.open(project_id) else {
            return Ok(());
        };
        let session = self.parts.sessions.get(session_id);
        let workflow_id = session
            .as_ref()
            .and_then(|session| session.workflow_id.clone());
        if let Some(workflow_id) = workflow_id.flatten().filter(|id| !id.is_empty()) {
            let workflows = WorkflowRepository::new(&database, &*repos.stamps, &*repos.failure_log);
            workflows.set_agent_grid(&workflow_id, grid)?;
        } else if session.as_ref().is_some_and(is_command_terminal_session) {
            (self.parts.record_command_terminal)(session_id, grid);
        } else if !session.as_ref().is_some_and(is_shell_pane_session) {
            SessionRepository::new(&database, &*repos.stamps).update_pty_grid(session_id, grid)?;
        }
        Ok(())
    }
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
