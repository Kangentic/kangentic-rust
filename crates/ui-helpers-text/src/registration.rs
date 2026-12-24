//! Lists that screens add themselves to and leave again.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Bound;
use std::rc::Rc;

/// A place in a list. Dropping it leaves the list, which is what a screen does when it goes.
#[must_use = "dropping it leaves the list at once"]
#[derive(Default)]
pub struct Registration(Option<Box<dyn FnOnce()>>);

impl Registration {
    /// `leave` runs when it is dropped.
    pub fn new(leave: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(leave)))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(leave) = self.0.take() {
            leave();
        }
    }
}

impl fmt::Debug for Registration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Registration")
    }
}

type Listener = Rc<dyn Fn()>;

/// Functions to call when something changes, in the order they were added. A clone is the same list.
#[derive(Clone, Default)]
pub(crate) struct Listeners(Rc<ListenerEntries>);

#[derive(Default)]
struct ListenerEntries {
    last: Cell<u64>,
    by_key: RefCell<BTreeMap<u64, Listener>>,
}

impl Listeners {
    pub(crate) fn add(&self, listener: impl Fn() + 'static) -> Registration {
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

    /// Calls everyone who was on the list when the call began, one that leaves during it included.
    pub(crate) fn call_all(&self) {
        let listeners: Vec<Listener> = self.0.by_key.borrow().values().cloned().collect();
        for listener in listeners {
            listener();
        }
    }

    /// Calls the list the way JavaScript walks a `Set`: one that leaves before its turn is skipped, and one
    /// that comes during the walk gets a turn.
    pub(crate) fn call_live(&self) {
        let mut last = 0;
        loop {
            let next = {
                let entries = self.0.by_key.borrow();
                let mut later = entries.range((Bound::Excluded(last), Bound::Unbounded));
                later.next().map(|(key, listener)| (*key, Rc::clone(listener)))
            };
            let Some((key, listener)) = next else {
                return;
            };
            last = key;
            listener();
        }
    }
}
