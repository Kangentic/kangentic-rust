//! Which sessions have a terminal with a find bar in this window, and whether the bar is open.
//!
//! The icon that opens a bar is in a window's header and the bar is in the terminal's pane, so they meet
//! here. A session has one terminal at a time, whichever part of the window holds it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use serde::Serialize;

use crate::registration::{Listeners, Registration};

struct TerminalFindEntry {
    key: u64,
    open: bool,
    toggle: Rc<dyn Fn()>,
}

type Entries = HashMap<String, TerminalFindEntry>;

/// The entry of a session. An empty id is no session.
fn entry_of<'a>(entries: &'a Entries, session_id: Option<&str>) -> Option<&'a TerminalFindEntry> {
    entries.get(session_id.filter(|session_id| !session_id.is_empty())?)
}

/// The find bars of one window. A clone is the same list.
#[derive(Clone, Default)]
pub struct TerminalFindRegistry {
    entries: Rc<RefCell<Entries>>,
    last_key: Rc<std::cell::Cell<u64>>,
    listeners: Listeners,
}

/// The state of a session's find bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TerminalFindState {
    /// The session has a terminal with a find bar in this window.
    pub available: bool,
    pub open: bool,
}

impl TerminalFindRegistry {
    /// Adds a session's bar. A bar that is mounted again registers before the old one leaves, and the old one
    /// then takes nothing with it.
    pub fn register(&self, session_id: &str, toggle: impl Fn() + 'static) -> Registration {
        let key = self.last_key.get() + 1;
        self.last_key.set(key);
        let entry = TerminalFindEntry {
            key,
            open: false,
            toggle: Rc::new(toggle),
        };
        let replaced = self
            .entries
            .borrow_mut()
            .insert(session_id.to_owned(), entry);
        drop(replaced);
        self.listeners.call_live();
        let (registry, session_id) = (self.clone(), session_id.to_owned());
        Registration::new(move || {
            let removed = {
                let mut entries = registry.entries.borrow_mut();
                let is_current = entries
                    .get(&session_id)
                    .is_some_and(|entry| entry.key == key);
                if is_current {
                    entries.remove(&session_id)
                } else {
                    None
                }
            };
            if removed.is_some() {
                registry.listeners.call_live();
            }
        })
    }

    pub fn set_open(&self, session_id: &str, open: bool) {
        let changed = {
            let mut entries = self.entries.borrow_mut();
            let entry = entries
                .get_mut(session_id)
                .filter(|entry| entry.open != open);
            entry.map(|entry| entry.open = open).is_some()
        };
        if changed {
            self.listeners.call_live();
        }
    }

    /// The state for a header's icon, to read again at each [`Self::subscribe`] call.
    #[must_use]
    pub fn state(&self, session_id: Option<&str>) -> TerminalFindState {
        let entries = self.entries.borrow();
        entry_of(&entries, session_id).map_or_else(TerminalFindState::default, |entry| {
            TerminalFindState {
                available: true,
                open: entry.open,
            }
        })
    }

    /// Opens or closes a session's bar.
    pub fn toggle(&self, session_id: Option<&str>) {
        let toggle = {
            let entries = self.entries.borrow();
            entry_of(&entries, session_id).map(|entry| Rc::clone(&entry.toggle))
        };
        if let Some(toggle) = toggle {
            toggle();
        }
    }

    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Registration {
        self.listeners.add(listener)
    }
}
