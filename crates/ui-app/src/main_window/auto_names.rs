//! Naming tasks, with a wait that ends when the task's session does.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_types::Session;
use kangentic_ui_helpers_text::page::{TimerId, Timers};
use kangentic_ui_hooks::auto_name_scheduler::{AutoNameStores, AutoNames};

use crate::app_window::AppStores;

/// Timers for one wait, which can be given up.
struct OneWait {
    timers: Rc<dyn Timers>,
    waiting: Rc<Cell<Option<TimerId>>>,
}

impl Timers for OneWait {
    fn now(&self) -> f64 {
        self.timers.now()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let waiting = Rc::clone(&self.waiting);
        let timer = self.timers.set_timeout(
            delay_ms,
            Box::new(move || {
                waiting.set(None);
                run();
            }),
        );
        self.waiting.set(Some(timer));
        timer
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers.clear_timeout(timer);
    }
}

/// An [`AutoNames`] for each task. It sets one timer in its life and keeps what it knows by task, so a task that
/// has its own can start over with a new one while the wait is not over.
pub(crate) struct NamesByTask {
    stores: AppStores,
    names: RefCell<HashMap<String, (AutoNames, Rc<OneWait>)>>,
}

impl NamesByTask {
    pub(super) fn new(stores: &AppStores) -> Self {
        Self {
            stores: stores.clone(),
            names: RefCell::default(),
        }
    }

    fn of(&self, task_id: &str) -> AutoNames {
        let mut names = self.names.borrow_mut();
        let entry = names.entry(task_id.to_owned()).or_insert_with(|| {
            let wait = Rc::new(OneWait {
                timers: Rc::clone(&self.stores.window.parts.timers),
                waiting: Rc::default(),
            });
            let stores = AutoNameStores {
                board: self.stores.board.store().clone(),
                config: self.stores.configs.store().clone(),
                sessions: self.stores.replica.store().clone(),
                projects: self.stores.configs.project_cache().clone(),
            };
            let window = Rc::new(self.stores.clone());
            (AutoNames::new(stores, window, Rc::clone(&wait) as _), wait)
        });
        entry.0.clone()
    }

    /// `scheduleAutoNameSuggestion`
    pub(crate) fn schedule(&self, session: &Session) {
        self.of(&session.task_id).schedule(session);
    }

    /// The task's session is over. The next one waits anew, unless this one had its turn.
    pub(crate) fn stop_waiting(&self, task_id: &str) {
        let mut names = self.names.borrow_mut();
        let waiting = names.get(task_id).and_then(|(_, wait)| wait.waiting.take());
        if let Some(timer) = waiting {
            self.stores.window.parts.timers.clear_timeout(timer);
            names.remove(task_id);
        }
    }
}
