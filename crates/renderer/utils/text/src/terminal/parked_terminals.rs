//! Which sessions' terminals are out of sight, behind the Backlog or a maximized window.
//!
//! Such a terminal drops its output, which the main process keeps. When it comes back it reads that again, so
//! it hears of its return here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexSet;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;

use crate::registration::{Listeners, Registration};

/// The terminals of one window that are out of sight.
pub struct ParkedTerminals {
    parked: RefCell<IndexSet<String>>,
    reveal_listeners: RefCell<HashMap<String, Listeners>>,
    trace: Rc<TerminalTrace>,
}

impl ParkedTerminals {
    #[must_use]
    pub fn new(trace: Rc<TerminalTrace>) -> Self {
        Self {
            parked: RefCell::default(),
            reveal_listeners: RefCell::default(),
            trace,
        }
    }

    #[must_use]
    pub fn is_parked(&self, session_id: &str) -> bool {
        self.parked.borrow().contains(session_id)
    }

    /// Replaces the set, and tells the terminals that came back.
    pub fn sync(&self, parked: IndexSet<String>) {
        let before = self.parked.replace(parked.clone());
        for session_id in parked.difference(&before) {
            self.trace
                .trace_terminal_renderer(Some(session_id), "terminal-park");
        }
        let revealed: Vec<&String> = before.difference(&parked).collect();
        for session_id in &revealed {
            self.trace
                .trace_terminal_renderer(Some(session_id), "terminal-reveal");
        }
        for session_id in revealed {
            let listeners = self.reveal_listeners.borrow().get(session_id).cloned();
            if let Some(listeners) = listeners {
                listeners.call_all();
            }
        }
    }

    /// Calls `listener` each time the session's terminal comes back.
    pub fn on_reveal(&self, session_id: &str, listener: impl Fn() + 'static) -> Registration {
        let mut by_session = self.reveal_listeners.borrow_mut();
        // A session nobody listens for any more leaves with the next one that joins.
        by_session.retain(|_, listeners| !listeners.is_empty());
        by_session
            .entry(session_id.to_owned())
            .or_default()
            .add(listener)
    }
}
