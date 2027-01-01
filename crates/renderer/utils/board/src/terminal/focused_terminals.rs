//! Which sessions' terminals the user can see, and a call for each one that comes back into view.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexSet;

use crate::registration::{Registration, Registry};
use crate::terminal::terminal_grid_registry::TerminalTrace;

type Listener = Rc<dyn Fn()>;

/// The sessions in `next` that are not in `previous`, in the order of `next`.
#[must_use]
pub fn compute_refocused(previous: &IndexSet<String>, next: &IndexSet<String>) -> Vec<String> {
    next.difference(previous).cloned().collect()
}

/// The terminals in view.
pub struct FocusedTerminals {
    session_ids: RefCell<IndexSet<String>>,
    listeners: RefCell<HashMap<String, Registry<Listener>>>,
    trace: Rc<TerminalTrace>,
}

impl FocusedTerminals {
    #[must_use]
    pub fn new(trace: Rc<TerminalTrace>) -> Self {
        Self {
            session_ids: RefCell::default(),
            listeners: RefCell::default(),
            trace,
        }
    }

    #[must_use]
    pub fn is_terminal_focused(&self, session_id: &str) -> bool {
        self.session_ids.borrow().contains(session_id)
    }

    /// Takes in the whole set of sessions in view, and calls the listeners of each one that was not.
    pub fn sync(&self, focused: &IndexSet<String>) {
        let previous = self.session_ids.replace(focused.clone());
        let refocused = compute_refocused(&previous, focused);
        for session_id in previous.difference(focused) {
            self.trace
                .trace_terminal_renderer(Some(session_id), "terminal-unfocus");
        }
        for session_id in &refocused {
            self.trace
                .trace_terminal_renderer(Some(session_id), "terminal-refocus");
        }
        for session_id in &refocused {
            let listeners = self.listeners.borrow().get(session_id).cloned();
            // The list as it is now: one that leaves during the walk is still called this time.
            for (_, listener) in listeners
                .map(|listeners| listeners.all())
                .unwrap_or_default()
            {
                listener();
            }
        }
    }

    /// Calls `listener` each time this session's terminal comes back into view.
    pub fn on_terminal_refocus(&self, session_id: &str, listener: Listener) -> Registration {
        let mut listeners = self.listeners.borrow_mut();
        // Lets go of the sessions whose last listener left.
        listeners.retain(|_, of_session| !of_session.is_empty());
        listeners
            .entry(session_id.to_owned())
            .or_default()
            .register(listener)
    }
}
