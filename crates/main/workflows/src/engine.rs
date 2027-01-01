//! Runs the workflows: looks at each one after a change, asks the pure core what to do, and does it.
//! `workflow-engine-host.ts`.

mod carry_out;
pub mod engine_app;
mod evaluate;
pub(super) mod memory_gate;
pub mod workflow_engine_core;
pub mod workflow_plan;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_shared_types::Task;

use self::carry_out::{FailedResume, FailedStart};
use crate::engine::engine_app::TaskKey;
use crate::error::Result;
use crate::service::changed::ChangedWindow;
use crate::service::project_probe::ProjectProbe;
use crate::workflows::Workflows;

/// Changes within this time are looked at together.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// How long after each failed look a project that cannot be read is looked at again.
const UNREAD_RETRY_DELAYS: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(300),
];
/// How many passes [`EngineStats`] is about.
const TIMING_WINDOW: usize = 200;

/// How long the last passes took.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineStats {
    pub samples: usize,
    pub p95_ms: f64,
    pub max_ms: f64,
}

/// A start that failed and is tried again later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StartBackoff {
    pub attempts: usize,
    /// In milliseconds since 1970.
    pub retry_at: f64,
}

/// `WorkflowEngineHost`
pub struct WorkflowEngine {
    this: Weak<Self>,
    workflows: Weak<Workflows>,
    timers: Rc<Timers>,
    pass_timer: Cell<Option<TimerId>>,
    is_evaluating: Cell<bool>,
    /// Something changed while a pass ran.
    is_dirty_again: Cell<bool>,
    is_disposed: Cell<bool>,
    in_flight: RefCell<HashSet<TaskKey>>,
    /// Those in flight that take an agent slot which no session shows yet.
    in_flight_slots: RefCell<HashSet<TaskKey>>,
    failed_starts: RefCell<IndexMap<TaskKey, FailedStart>>,
    /// The workflows whose links could not be dropped. Each is reported once.
    failed_drops: RefCell<HashSet<String>>,
    /// The workflows that resume after a reopen, or wait to try that again.
    reopen_resumes: RefCell<HashSet<String>>,
    failed_resumes: RefCell<HashMap<String, FailedResume>>,
    durations_ms: RefCell<VecDeque<f64>>,
    /// The workflows on each hidden board.
    hidden_boards: RefCell<HashMap<String, Vec<String>>>,
    /// What was read of the projects whose database is not open.
    unopened: RefCell<IndexMap<String, ProjectProbe>>,
    unread_reported: RefCell<HashSet<String>>,
    unread_retry: Cell<Option<TimerId>>,
    unread_retries: Cell<usize>,
}

impl fmt::Debug for WorkflowEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkflowEngine")
            .field("is_disposed", &self.is_disposed)
            .finish_non_exhaustive()
    }
}

impl WorkflowEngine {
    fn new(workflows: &Rc<Workflows>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            workflows: Rc::downgrade(workflows),
            timers: workflows.app.timers.clone(),
            pass_timer: Cell::default(),
            is_evaluating: Cell::default(),
            is_dirty_again: Cell::default(),
            is_disposed: Cell::default(),
            in_flight: RefCell::default(),
            in_flight_slots: RefCell::default(),
            failed_starts: RefCell::default(),
            failed_drops: RefCell::default(),
            reopen_resumes: RefCell::default(),
            failed_resumes: RefCell::default(),
            durations_ms: RefCell::default(),
            hidden_boards: RefCell::default(),
            unopened: RefCell::default(),
            unread_reported: RefCell::default(),
            unread_retry: Cell::default(),
            unread_retries: Cell::default(),
        })
    }

    /// Looks at the workflows soon.
    pub fn wake(&self) {
        if self.pass_timer.get().is_some() || self.is_disposed.get() {
            return;
        }
        let this = self.this.clone();
        let timer = self.timers.after(DEBOUNCE, move || {
            if let Some(engine) = this.upgrade() {
                engine.pass_timer.set(None);
                engine.run_pass();
            }
        });
        self.pass_timer.set(Some(timer));
    }

    #[must_use]
    pub fn stats(&self) -> EngineStats {
        let mut sorted: Vec<f64> = self.durations_ms.borrow().iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        let samples = sorted.len();
        EngineStats {
            samples,
            p95_ms: sorted.get(samples * 95 / 100).copied().unwrap_or(0.0),
            max_ms: sorted.last().copied().unwrap_or(0.0),
        }
    }

    /// Stops for good. What is under way goes on, and nothing new starts.
    pub fn dispose(&self) {
        self.is_disposed.set(true);
        for timer in [self.pass_timer.take(), self.unread_retry.take()] {
            self.clear(timer);
        }
        let starts = std::mem::take(&mut *self.failed_starts.borrow_mut());
        let resumes = std::mem::take(&mut *self.failed_resumes.borrow_mut());
        starts
            .values()
            .for_each(|failure| self.clear(failure.timer));
        resumes
            .values()
            .for_each(|failure| self.clear(failure.timer));
    }

    /// The next pass tries every failed start of the workflow again.
    pub fn retry_failed_starts(&self, workflow_id: &str) {
        let failed: Vec<TaskKey> = {
            let starts = self.failed_starts.borrow();
            let of_workflow = starts
                .iter()
                .filter(|(_, failure)| failure.workflow_id == workflow_id);
            of_workflow.map(|(key, _)| key.clone()).collect()
        };
        for key in &failed {
            self.forget_failed_start(key);
        }
    }

    /// `failedStart`
    #[must_use]
    pub fn failed_start(&self, project_id: &str, task_id: &str) -> Option<StartBackoff> {
        let key = TaskKey {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
        };
        let starts = self.failed_starts.borrow();
        starts.get(&key).map(|failure| StartBackoff {
            attempts: failure.attempts,
            retry_at: failure.retry_at,
        })
    }

    fn clear(&self, timer: Option<TimerId>) {
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }

    fn run_pass(&self) {
        if let (Some(engine), Some(workflows)) = (self.this.upgrade(), self.workflows.upgrade()) {
            let owner = workflows.clone();
            owner.detach(async move { engine.flush(&workflows).await });
        }
    }

    async fn flush(&self, workflows: &Rc<Workflows>) {
        if self.is_evaluating.get() {
            self.is_dirty_again.set(true);
            return;
        }
        self.is_evaluating.set(true);
        if let Err(error) = self.look_and_act(workflows).await {
            tracing::error!("[WORKFLOW] Evaluation failed: {error}");
            workflows.report(&error, "evaluate");
        }
        self.is_evaluating.set(false);
        if self.is_dirty_again.take() {
            self.wake();
        }
    }

    async fn look_and_act(&self, workflows: &Rc<Workflows>) -> Result<()> {
        let project_ids: Vec<String> = ids_of(workflows.app.projects.list()?);
        let mut unread = self
            .look_at_unopened_projects(workflows, &project_ids)
            .await?;
        if self.is_disposed.get() {
            return Ok(());
        }
        let started_at = workflows.app.event_loop.precise_ms();
        let hidden_ids = ids_of(workflows.app.projects.list_hidden()?);
        let pass = self.evaluate(workflows, &project_ids, &mut unread, &hidden_ids)?;
        self.record_duration(workflows.app.event_loop.precise_ms() - started_at);
        for intent in &pass.intents {
            self.carry_out(workflows, intent, &pass);
        }
        self.retry_unread_later(!unread.is_empty());
        Ok(())
    }

    fn record_duration(&self, duration_ms: f64) {
        let mut durations = self.durations_ms.borrow_mut();
        durations.push_back(duration_ms);
        if durations.len() > TIMING_WINDOW {
            durations.pop_front();
        }
    }

    /// `retryUnreadLater`
    fn retry_unread_later(&self, is_any_unread: bool) {
        if !is_any_unread {
            self.clear(self.unread_retry.take());
            self.unread_retries.set(0);
            return;
        }
        if self.unread_retry.get().is_some() || self.is_disposed.get() {
            return;
        }
        let retries = self.unread_retries.get();
        let delay = UNREAD_RETRY_DELAYS[retries.min(UNREAD_RETRY_DELAYS.len() - 1)];
        self.unread_retries.set(retries + 1);
        let this = self.this.clone();
        let timer = self.timers.after(delay, move || {
            if let Some(engine) = this.upgrade() {
                engine.unread_retry.set(None);
                engine.wake();
            }
        });
        self.unread_retry.set(Some(timer));
    }
}

fn ids_of(projects: Vec<kangentic_shared_types::Project>) -> Vec<String> {
    projects.into_iter().map(|project| project.id).collect()
}

impl Workflows {
    /// `registerWorkflowEngine`: from here on workflows run, and tools are answered. `window` sends
    /// `workflow:changed`.
    ///
    /// Whoever has the board's events and the sessions passes on what the original listens to: each change of a
    /// board to [`board_changed`](Self::board_changed), and each session that exits or is removed to
    /// [`wake_engine`](Self::wake_engine).
    pub fn register_engine(self: &Rc<Self>, window: ChangedWindow) -> Rc<WorkflowEngine> {
        if let Some(former) = self.engine() {
            former.dispose();
        }
        let engine = WorkflowEngine::new(self);
        *self.engine.borrow_mut() = Some(engine.clone());
        self.set_ready(true);
        self.set_changed_window(Some(window));
        let woken = engine.clone();
        self.set_wake(Some(Rc::new(move |retry_workflow_id| {
            if let Some(workflow_id) = retry_workflow_id.filter(|id| !id.is_empty()) {
                woken.retry_failed_starts(workflow_id);
            }
            woken.wake();
        })));
        engine.wake();
        engine
    }

    /// `getWorkflowEngine`
    #[must_use]
    pub fn engine(&self) -> Option<Rc<WorkflowEngine>> {
        self.engine.borrow().clone()
    }

    /// What the engine does when a board changed. `is_task_deleted` is the change `task-deleted`. The windows hear of a
    /// deleted task without an engine too.
    pub fn board_changed(&self, project_id: &str, is_task_deleted: bool) {
        if let Some(engine) = self.engine() {
            engine.wake();
        }
        if is_task_deleted {
            self.notify_open_workflows(project_id);
        }
    }

    /// `notifyOpenWorkflows`: a deleted task may have been a link's end in any workflow of the project.
    fn notify_open_workflows(&self, project_id: &str) {
        let list = || -> Result<()> {
            let database = self.database(project_id)?;
            for workflow in self.workflows_in(&database).list_open()? {
                self.notify_changed(project_id, &workflow.id);
            }
            Ok(())
        };
        if let Err(error) = list() {
            self.report(&error, "open_workflows_read");
        }
    }

    /// The remover that `registerWorkflowEngine` gives to `setHomeLinkRemover`: takes a deleted task's links out
    /// of its workflow's home.
    ///
    /// # Errors
    /// When the home's database fails.
    pub fn remove_home_links(&self, task: &Task) -> Result<()> {
        let Some(home_project_id) = &task.workflow_project_id else {
            return Ok(());
        };
        if let Some(database) = self.existing_database(home_project_id)? {
            self.links_in(&database).delete_for_task(&task.id)?;
        }
        Ok(())
    }
}
