//! What the session manager tells, and to whom.
//!
//! The original is a Node `EventEmitter`. A listener asks for one kind of event, hears it on the caller's
//! stack, and may add and remove listeners, or make the manager tell more, while it runs.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use kangentic_shared_types::{ActivityReason, ActivityState, SessionEvent};

/// One thing that happened.
#[derive(Debug, Clone, PartialEq)]
pub enum ManagerEvent {
    /// `event`: a hook of the session's agent.
    Event {
        session_id: String,
        event: Box<SessionEvent>,
    },
    /// `activity`
    Activity {
        session_id: String,
        activity: ActivityState,
        reason: Option<ActivityReason>,
    },
    /// `agent-ran`: the agent showed that it started.
    AgentRan { session_id: String },
    /// `data-tap`: output of a session somebody asked the output of.
    DataTap {
        session_id: String,
        data: String,
        end_offset: f64,
    },
    /// `exit`
    Exit {
        session_id: String,
        exit_code: i32,
        intentional: bool,
    },
}

/// The name of an event, which a listener asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Event,
    Activity,
    AgentRan,
    DataTap,
    Exit,
}

impl ManagerEvent {
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Event { .. } => EventKind::Event,
            Self::Activity { .. } => EventKind::Activity,
            Self::AgentRan { .. } => EventKind::AgentRan,
            Self::DataTap { .. } => EventKind::DataTap,
            Self::Exit { .. } => EventKind::Exit,
        }
    }
}

type Listener = Rc<dyn Fn(&ManagerEvent)>;

struct Entry {
    number: u64,
    kind: EventKind,
    listener: Listener,
}

#[derive(Default)]
struct Listeners {
    so_far: Cell<u64>,
    entries: RefCell<Vec<Entry>>,
}

/// The listeners of one manager.
#[derive(Default)]
pub struct Events(Rc<Listeners>);

/// Ends the listening when it is dropped.
#[must_use = "the listener is removed when this is dropped"]
pub struct Subscription {
    number: u64,
    listeners: Weak<Listeners>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let Some(listeners) = self.listeners.upgrade() else {
            return;
        };
        let mut entries = listeners.entries.borrow_mut();
        let removed = entries
            .iter()
            .position(|entry| entry.number == self.number)
            .map(|index| entries.remove(index));
        // What the listener held is dropped only after the list is free again.
        drop(entries);
        drop(removed);
    }
}

impl Events {
    /// `on(kind, listener)`
    pub fn on(&self, kind: EventKind, listener: impl Fn(&ManagerEvent) + 'static) -> Subscription {
        let number = self.0.so_far.get();
        self.0.so_far.set(number + 1);
        self.0.entries.borrow_mut().push(Entry {
            number,
            kind,
            listener: Rc::new(listener),
        });
        Subscription {
            number,
            listeners: Rc::downgrade(&self.0),
        }
    }

    /// `emit`: tells everybody who listened when it was called, also one that another listener removes
    /// meanwhile. Whether there was anybody.
    pub fn emit(&self, event: &ManagerEvent) -> bool {
        let kind = event.kind();
        let listeners: Vec<Listener> = self
            .0
            .entries
            .borrow()
            .iter()
            .filter(|entry| entry.kind == kind)
            .map(|entry| entry.listener.clone())
            .collect();
        for listener in &listeners {
            listener(event);
        }
        !listeners.is_empty()
    }

    #[must_use]
    pub fn listener_count(&self) -> usize {
        self.0.entries.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran() -> ManagerEvent {
        ManagerEvent::AgentRan {
            session_id: "one".to_owned(),
        }
    }

    #[test]
    fn tells_only_those_who_asked_for_the_kind() {
        let events = Events::default();
        let heard = Rc::new(Cell::new(0));
        let count = heard.clone();
        let listening = events.on(EventKind::AgentRan, move |_| count.set(count.get() + 1));
        let exit = ManagerEvent::Exit {
            session_id: "one".to_owned(),
            exit_code: 0,
            intentional: false,
        };
        assert!(!events.emit(&exit));
        assert!(events.emit(&ran()));
        drop(listening);
        assert!(!events.emit(&ran()));
        assert_eq!(heard.get(), 1);
    }

    /// Node copies the list before it calls anybody.
    #[test]
    fn a_listener_can_remove_and_add_listeners_while_it_runs() {
        let events = Rc::new(Events::default());
        let heard: Rc<RefCell<Vec<&str>>> = Rc::default();
        let second: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let late: Rc<RefCell<Vec<Subscription>>> = Rc::default();
        let (log, to_remove, added, source) = (
            heard.clone(),
            second.clone(),
            late.clone(),
            Rc::downgrade(&events),
        );
        let _first = events.on(EventKind::AgentRan, move |_| {
            log.borrow_mut().push("first");
            to_remove.take();
            let log = log.clone();
            let listening = source
                .upgrade()
                .unwrap()
                .on(EventKind::AgentRan, move |_| log.borrow_mut().push("late"));
            added.borrow_mut().push(listening);
        });
        let log = heard.clone();
        *second.borrow_mut() = Some(events.on(EventKind::AgentRan, move |_| log.borrow_mut().push("second")));
        events.emit(&ran());
        assert_eq!(heard.take(), ["first", "second"]);
        events.emit(&ran());
        assert_eq!(heard.take(), ["first", "late"]);
    }
}
