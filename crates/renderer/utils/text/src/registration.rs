//! Lists of listeners that screens add themselves to and leave again.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ops::Bound;
use std::rc::Rc;

pub use kangentic_ui_utils_board::Registration;

type Listener<Event> = Rc<dyn Fn(&Event)>;

/// Functions to call when something changes, in the order they were added. A clone is the same list.
/// Each gets an `Event`, which is nothing for most.
pub(crate) struct Listeners<Event: 'static = ()>(Rc<ListenerEntries<Event>>);

struct ListenerEntries<Event> {
    last: Cell<u64>,
    by_key: RefCell<BTreeMap<u64, Listener<Event>>>,
}

impl<Event> Clone for Listeners<Event> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Event> Default for Listeners<Event> {
    fn default() -> Self {
        Self(Rc::new(ListenerEntries {
            last: Cell::new(0),
            by_key: RefCell::default(),
        }))
    }
}

impl Listeners {
    pub(crate) fn add(&self, listener: impl Fn() + 'static) -> Registration {
        self.add_with(move |()| listener())
    }

    /// Calls everyone who was on the list when the call began, one that leaves during it included.
    pub(crate) fn call_all(&self) {
        let listeners: Vec<Listener<()>> = self.0.by_key.borrow().values().cloned().collect();
        for listener in listeners {
            listener(&());
        }
    }

    /// See [`call_live_with`](Self::call_live_with).
    pub(crate) fn call_live(&self) {
        self.call_live_with(&());
    }
}

impl<Event> Listeners<Event> {
    pub(crate) fn add_with(&self, listener: impl Fn(&Event) + 'static) -> Registration {
        let key = self.0.last.get() + 1;
        self.0.last.set(key);
        self.0.by_key.borrow_mut().insert(key, Rc::new(listener));
        let entries = Rc::clone(&self.0);
        Registration::new(move || {
            let left = entries.by_key.borrow_mut().remove(&key);
            drop(left);
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.by_key.borrow().is_empty()
    }

    /// Calls the list the way JavaScript walks a `Set`: one that leaves before its turn is skipped, and one
    /// that comes during the walk gets a turn.
    pub(crate) fn call_live_with(&self, event: &Event) {
        let mut last = 0;
        loop {
            let next = {
                let entries = self.0.by_key.borrow();
                let mut later = entries.range((Bound::Excluded(last), Bound::Unbounded));
                later
                    .next()
                    .map(|(key, listener)| (*key, Rc::clone(listener)))
            };
            let Some((key, listener)) = next else {
                return;
            };
            last = key;
            listener(event);
        }
    }
}
