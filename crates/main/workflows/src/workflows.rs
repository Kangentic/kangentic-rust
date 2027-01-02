//! The one object that owns the state of the app's workflows.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::task::{Context, Waker};

use futures_util::FutureExt;
use kangentic_db_repositories::{
    AutomationRepository, SessionRepository, SwimlaneRepository, TaskLinkRepository,
    TaskRepository, WorkflowRepository,
};
use rusqlite::Connection;

use crate::agent::AgentState;
use crate::agent::agent_effort::AgentEfforts;
use crate::app::{App, Database};
use crate::engine::WorkflowEngine;
use crate::engine::memory_gate::WorkflowMemoryGate;
use crate::error::{Result, WorkflowError};
use crate::recovery::catch_up::CatchUp;
use crate::recovery::hang_check::HangCheck;
use crate::recovery::recovery_state::RecoveryStates;
use crate::recovery::{AttemptRunner, gate_key};
use crate::service::changed::ChangedPushes;

/// Asks the engine for another look, and to try one workflow's failed starts again.
pub type Wake = Rc<dyn Fn(Option<&str>)>;

/// Whether a session is stopped at its account's usage limit and goes on by itself once an account has room.
pub type LimitWait = Rc<dyn Fn(&str) -> bool>;

/// The app's workflows. The app makes one, on the thread that owns its databases.
pub struct Workflows {
    pub(crate) this: Weak<Self>,
    pub(crate) app: App,
    pub(crate) changed: ChangedPushes,
    recovery: RecoveryStates,
    /// Nothing in it calls out of the crate.
    pub(crate) memory_gate: RefCell<WorkflowMemoryGate>,
    pub(crate) attempt_runner: RefCell<Option<AttemptRunner>>,
    pub(crate) hang_check: HangCheck,
    efforts: AgentEfforts,
    pub(crate) agent: AgentState,
    wake: RefCell<Option<Wake>>,
    limit_wait: RefCell<Option<LimitWait>>,
    pub(crate) engine: RefCell<Option<Rc<WorkflowEngine>>>,
    pub(crate) catch_up: RefCell<Option<CatchUp>>,
    is_ready: Cell<bool>,
}

impl fmt::Debug for Workflows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Workflows")
            .field("is_ready", &self.is_ready)
            .finish_non_exhaustive()
    }
}

impl Workflows {
    #[must_use]
    pub fn new(app: App) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            changed: ChangedPushes::default(),
            recovery: {
                let recovery = RecoveryStates::new(app.timers.clone());
                let this = this.clone();
                recovery.set_forget_listener(Some(Rc::new(move |task_id| {
                    if let Some(workflows) = this.upgrade() {
                        workflows
                            .memory_gate
                            .borrow_mut()
                            .drop_key(&gate_key(task_id));
                    }
                })));
                recovery
            },
            memory_gate: RefCell::default(),
            attempt_runner: RefCell::default(),
            hang_check: HangCheck::default(),
            efforts: AgentEfforts::default(),
            agent: AgentState::default(),
            wake: RefCell::default(),
            limit_wait: RefCell::default(),
            engine: RefCell::default(),
            catch_up: RefCell::default(),
            is_ready: Cell::new(false),
            app,
        })
    }

    /// The recovery of the tasks whose agent stopped too soon.
    #[must_use]
    pub const fn recovery(&self) -> &RecoveryStates {
        &self.recovery
    }

    /// The effort each workflow's agent runs at.
    #[must_use]
    pub const fn efforts(&self) -> &AgentEfforts {
        &self.efforts
    }

    /// `setWorkflowRuntimeContext`: says whether the rest of the app is up, so tools may be answered.
    pub fn set_ready(&self, is_ready: bool) {
        self.is_ready.set(is_ready);
    }

    /// `workflowRuntimeContext`, which has no context until the app is up.
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.is_ready.get()
    }

    /// `requireWorkflowRuntimeContext`
    ///
    /// # Errors
    /// While the app starts.
    pub fn require_ready(&self) -> std::result::Result<(), WorkflowError> {
        if self.is_ready() {
            return Ok(());
        }
        Err(WorkflowError::Refused(
            "Workflows are not ready yet. Try again in a moment.".to_owned(),
        ))
    }

    /// `setWorkflowWake`
    pub fn set_wake(&self, wake: Option<Wake>) {
        *self.wake.borrow_mut() = wake;
    }

    /// Who knows which sessions wait at a usage limit. Until then none does.
    pub fn set_limit_wait(&self, limit_wait: Option<LimitWait>) {
        *self.limit_wait.borrow_mut() = limit_wait;
    }

    /// Whether the session waits at its account's usage limit. It looks idle or hung, and is neither: a pause would end what
    /// is about to go on, and a check or a nudge would only meet the same limit.
    #[must_use]
    pub fn is_waiting_at_limit(&self, session_id: &str) -> bool {
        let limit_wait = self.limit_wait.borrow().clone();
        limit_wait.is_some_and(|is_waiting| is_waiting(session_id))
    }

    /// `wakeWorkflowEngine`
    pub fn wake_engine(&self, retry_workflow_id: Option<&str>) {
        let wake = self.wake.borrow().clone();
        if let Some(wake) = wake {
            wake(retry_workflow_id);
        }
    }

    /// Reports a failure that was caught here to the chokepoint `workflow_engine`. `stage` is a fixed word.
    pub(crate) fn report(&self, error: &WorkflowError, stage: &'static str) {
        self.app.reports.report(error, stage);
    }

    /// Runs work that nobody waits for. As with a call of an `async` function, what comes before the first wait
    /// happens now.
    pub(crate) fn detach(&self, work: impl Future<Output = ()> + 'static) {
        let mut work = work.boxed_local();
        let mut now = Context::from_waker(Waker::noop());
        // Whoever runs it polls it again, which is when its first wait learns whom to wake.
        if work.poll_unpin(&mut now).is_pending() {
            self.app.background.spawn(work);
        }
    }

    /// `getProjectDb`
    pub(crate) fn database(&self, project_id: &str) -> Result<Database> {
        self.app.databases.get(project_id)
    }

    /// `getExistingProjectDb`
    pub(crate) fn existing_database(&self, project_id: &str) -> Result<Option<Database>> {
        self.app.databases.existing(project_id)
    }

    pub(crate) fn tasks_in<'a>(&'a self, database: &'a Connection) -> TaskRepository<'a> {
        TaskRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn columns_in<'a>(&'a self, database: &'a Connection) -> SwimlaneRepository<'a> {
        SwimlaneRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn workflows_in<'a>(&'a self, database: &'a Connection) -> WorkflowRepository<'a> {
        WorkflowRepository::new(database, &*self.app.stamps, &*self.app.failure_log)
    }

    pub(crate) fn links_in<'a>(&'a self, database: &'a Connection) -> TaskLinkRepository<'a> {
        TaskLinkRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn sessions_in<'a>(&'a self, database: &'a Connection) -> SessionRepository<'a> {
        SessionRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn automations_in<'a>(
        &'a self,
        database: &'a Connection,
    ) -> AutomationRepository<'a> {
        AutomationRepository::new(database, &*self.app.stamps, &*self.app.failure_log)
    }
}
