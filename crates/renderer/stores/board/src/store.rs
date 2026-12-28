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
    ///
    /// As in zustand, a listener gets the state as it is when its turn comes, which is newer than this change
    /// when an earlier listener made one. Its fields are all that changed since before this change. A listener
    /// that is removed meanwhile is not told, and one that is added is.
    pub fn set(&self, change: impl FnOnce(&mut S)) -> Vec<S::Field> {
        let before = self.get();
        let mut next = S::clone(&before);
        change(&mut next);
        let changed = next.changes_since(&before);
        if changed.is_empty() {
            return changed;
        }
        self.0.now.replace(Rc::new(next));
        let mut told = None;
        while let Some((id, listener)) = self.listener_after(told) {
            let now = self.get();
            listener(&now, &now.changes_since(&before));
            told = Some(id);
        }
        changed
    }

    /// The listener that comes after the one with this id. They are kept in the order they came.
    fn listener_after(&self, told: Option<u64>) -> Option<(u64, Listener<S>)> {
        let listeners = self.0.listeners.borrow();
        let next = listeners.partition_point(|(id, _)| told.is_some_and(|told| *id <= told));
        listeners.get(next).cloned()
    }

    /// Calls `listener` after every change with the new state and the fields that changed, until what comes
    /// back is dropped.
    #[must_use = "dropping it ends the subscription"]
    pub fn subscribe(&self, listener: impl Fn(&S, &[S::Field]) + 'static) -> Subscription {
        let id = self.0.next_listener.get();
        self.0.next_listener.set(id + 1);
        self.0.listeners.borrow_mut().push((id, Rc::new(listener)));
        let store: Weak<Inner<S>> = Rc::downgrade(&self.0);
        Subscription::new(move || {
            if let Some(store) = store.upgrade() {
                let ended = {
                    let mut listeners = store.listeners.borrow_mut();
                    // They are kept in the order they came.
                    let place = listeners.binary_search_by_key(&id, |(known, _)| *known);
                    place.ok().map(|place| listeners.remove(place))
                };
                // It can hold a subscription of its own, which borrows the list again when it goes.
                drop(ended);
            }
        })
    }
}

/// Ends the subscription when it is dropped.
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl Subscription {
    /// `end` runs once, when this is dropped.
    #[must_use = "dropping it ends the subscription"]
    pub fn new(end: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(end)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}

/// Writes a state's struct, the list of its fields, and the comparison between two of them.
///
/// The text after a field is its name in the original, which the recordings use. A field starts at its default,
/// or at what follows `or`. `ui-stores` writes its states with it too.
#[doc(hidden)]
#[macro_export]
macro_rules! state {
    (
        $(#[$state_meta:meta])*
        $state:ident, $(#[$field_meta:meta])* $fields:ident {
            $($(#[$meta:meta])* $name:ident: $kind:ty = $variant:ident $text:literal $(or $initial:expr)?,)+
        }
    ) => {
        $(#[$state_meta])*
        #[derive(Debug, Clone, serde::Serialize)]
        pub struct $state {
            $($(#[$meta])* #[serde(rename = $text)] pub $name: $kind,)+
        }

        impl Default for $state {
            fn default() -> Self {
                Self {
                    $($name: $crate::initial!($($initial)?),)+
                }
            }
        }

        $(#[$field_meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $fields {
            $($variant,)+
        }

        impl $fields {
            /// The field's name in the original.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl $crate::State for $state {
            type Field = $fields;

            fn changes_since(&self, before: &Self) -> Vec<$fields> {
                let mut changed = Vec::new();
                $(if self.$name != before.$name {
                    changed.push($fields::$variant);
                })+
                changed
            }
        }
    };
}
#[doc(hidden)]
#[macro_export]
macro_rules! initial {
    () => {
        Default::default()
    };
    ($initial:expr) => {
        $initial
    };
}
pub(crate) use state;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shared;

    state! {
        Sample, SampleField {
            names: Shared<Vec<String>> = Names "names",
            open: bool = Open "open",
        }
    }

    #[test]
    fn tells_only_what_changed() {
        let store = Store::<Sample>::default();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        let subscription = store.subscribe(move |state, changed| {
            hears.borrow_mut().push((state.open, changed.to_vec()))
        });

        assert_eq!(store.set(|state| state.open = true), [SampleField::Open]);
        assert!(store.set(|state| state.open = true).is_empty());
        // A new list is a change, whatever it holds.
        assert_eq!(
            store.set(|state| state.names = Shared::default()),
            [SampleField::Names]
        );
        assert_eq!(
            *heard.borrow(),
            [
                (true, vec![SampleField::Open]),
                (true, vec![SampleField::Names])
            ]
        );

        drop(subscription);
        store.set(|state| state.open = false);
        assert_eq!(heard.borrow().len(), 2);
        assert_eq!(SampleField::Names.as_str(), "names");
    }

    #[test]
    fn a_listener_can_change_the_store() {
        let store = Store::<Sample>::default();
        let inner = store.clone();
        let _subscription = store.subscribe(move |state, _| {
            if state.names.is_empty() {
                inner.set(|state| state.names.change(|names| names.push("a".to_owned())));
            }
        });
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        let _later = store.subscribe(move |state, changed| {
            hears
                .borrow_mut()
                .push((state.names.len(), changed.to_vec()));
        });
        store.set(|state| state.open = true);
        assert_eq!(*store.get().names, ["a"]);
        assert!(store.get().open);
        // Who comes later hears of the change in the listener first, and never gets the state before it.
        assert_eq!(
            *heard.borrow(),
            [
                (1, vec![SampleField::Names]),
                (1, vec![SampleField::Names, SampleField::Open])
            ]
        );
    }

    #[test]
    fn listeners_come_and_go_while_others_are_told() {
        let store = Store::<Sample>::default();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hear = |name: &'static str| {
            let hears = Rc::clone(&heard);
            move |_: &Sample, _: &[SampleField]| hears.borrow_mut().push(name)
        };
        let removed: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let added: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let (removes, adds, inner) = (Rc::clone(&removed), Rc::clone(&added), store.clone());
        let new = hear("added");
        let _first = store.subscribe(move |_, _| {
            drop(removes.take());
            if adds.borrow().is_none() {
                adds.replace(Some(inner.subscribe(new.clone())));
            }
        });
        removed.replace(Some(store.subscribe(hear("removed"))));
        store.set(|state| state.open = true);
        assert_eq!(*heard.borrow(), ["added"]);
    }

    #[test]
    fn a_listener_can_hold_a_subscription() {
        let store = Store::<Sample>::default();
        let held = store.subscribe(|_, _| ());
        let holder = store.subscribe(move |_, _| {
            let _ = &held;
        });
        drop(holder);
        assert!(store.0.listeners.borrow().is_empty());
    }
}
