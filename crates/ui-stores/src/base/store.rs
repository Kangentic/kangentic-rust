//! Where a state lives while the window runs: what `create()` of zustand is in the original.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// A state made of fields, each with a name, that can tell which of them changed.
pub trait State: Clone + Default + 'static {
    type Field: Copy + PartialEq + 'static;

    /// The fields that are another value here than in `before`, in the order the state lists them.
    fn changes_since(&self, before: &Self) -> Vec<Self::Field>;
}

type Listener<S> = Rc<dyn Fn(&S, &[<S as State>::Field])>;

struct Inner<S: State> {
    now: RefCell<Rc<S>>,
    listeners: RefCell<Vec<(u64, Listener<S>)>>,
    next_listener: Cell<u64>,
}

/// Holds one state, and tells who listens which fields changed. A clone is the same store.
///
/// It knows no screen library. A screen subscribes, and draws again when a field it reads is among the
/// changed ones.
pub struct Store<S: State>(Rc<Inner<S>>);

impl<S: State> Clone for Store<S> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<S: State> Default for Store<S> {
    fn default() -> Self {
        Self::new(S::default())
    }
}

impl<S: State> Store<S> {
    #[must_use]
    pub fn new(state: S) -> Self {
        Self(Rc::new(Inner {
            now: RefCell::new(Rc::new(state)),
            listeners: RefCell::default(),
            next_listener: Cell::new(0),
        }))
    }

    /// The state as it is now. What comes back does not change any more, so work that waits for an answer
    /// asks again afterwards.
    #[must_use]
    pub fn get(&self) -> Rc<S> {
        Rc::clone(&self.0.now.borrow())
    }

    /// Makes a change, tells who listens, and gives back which fields are new. Nothing is borrowed while the
    /// listeners run, so they can read the store and change it.
    pub fn set(&self, change: impl FnOnce(&mut S)) -> Vec<S::Field> {
        let before = self.get();
        let mut next = S::clone(&before);
        change(&mut next);
        let changed = next.changes_since(&before);
        if changed.is_empty() {
            return changed;
        }
        let next = Rc::new(next);
        self.0.now.replace(Rc::clone(&next));
        let listeners: Vec<Listener<S>> = self
            .0
            .listeners
            .borrow()
            .iter()
            .map(|(_, listener)| Rc::clone(listener))
            .collect();
        for listener in listeners {
            listener(&next, &changed);
        }
        changed
    }

    /// Calls `listener` after every change with the new state and the fields that changed, until what comes
    /// back is dropped.
    #[must_use = "dropping it ends the subscription"]
    pub fn subscribe(&self, listener: impl Fn(&S, &[S::Field]) + 'static) -> Subscription {
        let id = self.0.next_listener.get();
        self.0.next_listener.set(id + 1);
        self.0.listeners.borrow_mut().push((id, Rc::new(listener)));
        let store: Weak<Inner<S>> = Rc::downgrade(&self.0);
        Subscription(Some(Box::new(move || {
            if let Some(store) = store.upgrade() {
                store.listeners.borrow_mut().retain(|(known, _)| *known != id);
            }
        })))
    }
}

/// Ends the subscription when it is dropped.
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}
