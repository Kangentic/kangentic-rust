//! Tells a phone's board when the words on a starting task change, such as "Creating worktree...".
//!
//! A start goes through several of them in a second, and each one costs a phone a whole board. So a task is told
//! of at once, and then once a second at most. The end of the words is always told.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_transition_engine::spawn::spawn_progress::{SPAWN_PROGRESS_TTL_MS, SpawnProgress};

use crate::app::Asked;
use crate::listeners::{Listeners, Listening};
use crate::report::PhoneReports;

const THROTTLE: Duration = Duration::from_secs(1);

struct TaskThrottle {
    /// What was told last.
    delivered: Option<String>,
    /// What came last.
    latest: Option<String>,
    /// Runs for a second after a telling, and tells what came meanwhile.
    window: Option<TimerId>,
    touched_at: f64,
    /// Looked up at the first telling somebody hears. A task never changes its project.
    project_id: Option<String>,
}

/// A task with other words on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnProgressChanged {
    pub project_id: String,
    pub task_id: String,
}

/// Which project a task belongs to. `None` when it is in none.
pub type ProjectOfTask = Box<dyn Fn(&str) -> Asked<Option<String>>>;

pub struct SpawnProgressFeed {
    project_of_task: ProjectOfTask,
    timers: Rc<Timers>,
    reports: Rc<dyn PhoneReports>,
    states: RefCell<IndexMap<String, TaskThrottle>>,
    listeners: Listeners<SpawnProgressChanged>,
    /// Listens until it is dropped.
    subscription: RefCell<Option<Box<dyn Any>>>,
    disposed: Cell<bool>,
    this: Weak<Self>,
}

impl SpawnProgressFeed {
    #[must_use]
    pub fn new(
        project_of_task: ProjectOfTask,
        timers: Rc<Timers>,
        reports: Rc<dyn PhoneReports>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            project_of_task,
            timers,
            reports,
            states: RefCell::default(),
            listeners: Listeners::default(),
            subscription: RefCell::default(),
            disposed: Cell::new(false),
            this: Weak::clone(this),
        })
    }

    pub fn start(&self, progress: &SpawnProgress) {
        if self.disposed.get() || self.subscription.borrow().is_some() {
            return;
        }
        let this = Weak::clone(&self.this);
        let subscription = progress.on_change(Rc::new(move |task_id, label| {
            if let Some(this) = this.upgrade() {
                this.on_change(task_id, label);
            }
        }));
        self.subscription.replace(Some(Box::new(subscription)));
    }

    pub fn on_changed(
        &self,
        listener: impl Fn(&SpawnProgressChanged) + 'static,
    ) -> Listening<SpawnProgressChanged> {
        self.listeners.add(listener)
    }

    fn on_change(&self, task_id: &str, label: Option<&str>) {
        if self.disposed.get() {
            return;
        }
        let now = self.timers.now_ms();
        self.prune_stale(now);
        {
            let mut states = self.states.borrow_mut();
            // A start that was given up ends its words whether it had any or not.
            if label.is_none() && !states.contains_key(task_id) {
                return;
            }
            let state = states
                .entry(task_id.to_owned())
                .or_insert_with(|| TaskThrottle {
                    delivered: None,
                    latest: None,
                    window: None,
                    touched_at: now,
                    project_id: None,
                });
            state.latest = label.map(str::to_owned);
            state.touched_at = now;
            if state.window.is_some() {
                return;
            }
        }
        self.deliver(task_id);
    }

    fn deliver(&self, task_id: &str) {
        let is_over = {
            let mut states = self.states.borrow_mut();
            let Some(state) = states.get_mut(task_id) else {
                return;
            };
            if state.latest == state.delivered {
                return;
            }
            state.delivered.clone_from(&state.latest);
            state.latest.is_none()
        };
        self.tell(task_id);
        if is_over {
            self.states.borrow_mut().shift_remove(task_id);
            return;
        }
        let this = Weak::clone(&self.this);
        let task = task_id.to_owned();
        let window = self.timers.after(THROTTLE, move || {
            let Some(this) = this.upgrade() else {
                return;
            };
            if let Some(state) = this.states.borrow_mut().get_mut(&task) {
                state.window = None;
            }
            this.deliver(&task);
        });
        match self.states.borrow_mut().get_mut(task_id) {
            Some(state) => state.window = Some(window),
            // It was disposed while it told.
            None => self.timers.clear(window),
        }
    }

    fn tell(&self, task_id: &str) {
        // With nobody there the projects are not searched.
        if self.listeners.is_empty() {
            return;
        }
        let known = self
            .states
            .borrow()
            .get(task_id)
            .and_then(|state| state.project_id.clone());
        let project_id =
            match known.map_or_else(|| (self.project_of_task)(task_id), |known| Ok(Some(known))) {
                Ok(Some(project_id)) if !project_id.is_empty() => project_id,
                // The next words ask again. The same ones do not.
                Ok(_) => return,
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "[mobile-bridge] could not resolve the project for a spawn-progress change"
                    );
                    self.reports.failed(&*error, &[("stage", "spawn_feed")]);
                    return;
                }
            };
        if let Some(state) = self.states.borrow_mut().get_mut(task_id) {
            state.project_id = Some(project_id.clone());
        }
        self.listeners.tell(&SpawnProgressChanged {
            project_id,
            task_id: task_id.to_owned(),
        });
    }

    /// Words nobody touched for two minutes are gone from the desktop without a word. The phone is told then.
    fn prune_stale(&self, now: f64) {
        let stale: Vec<String> = self
            .states
            .borrow()
            .iter()
            .filter(|(_, state)| {
                state.window.is_none() && now - state.touched_at > SPAWN_PROGRESS_TTL_MS
            })
            .map(|(task_id, _)| task_id.clone())
            .collect();
        for task_id in stale {
            let was_told = self
                .states
                .borrow()
                .get(&task_id)
                .is_some_and(|state| state.delivered.is_some());
            if was_told {
                self.tell(&task_id);
            }
            self.states.borrow_mut().shift_remove(&task_id);
        }
    }

    pub fn dispose(&self) {
        self.disposed.set(true);
        self.subscription.take();
        for state in self.states.take().into_values() {
            if let Some(window) = state.window {
                self.timers.clear(window);
            }
        }
        self.listeners.clear();
    }
}
