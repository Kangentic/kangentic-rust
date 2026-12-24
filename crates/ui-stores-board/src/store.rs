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
        Subscription::new(move || {
            if let Some(store) = store.upgrade() {
                store.listeners.borrow_mut().retain(|(known, _)| *known != id);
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
/// or at what follows `or`.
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
                    $($name: $crate::store::initial!($($initial)?),)+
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

        impl $crate::store::State for $state {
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
macro_rules! initial {
    () => {
        Default::default()
    };
    ($initial:expr) => {
        $initial
    };
}
pub(crate) use {initial, state};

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
        let subscription =
            store.subscribe(move |state, changed| hears.borrow_mut().push((state.open, changed.to_vec())));

        assert_eq!(store.set(|state| state.open = true), [SampleField::Open]);
        assert!(store.set(|state| state.open = true).is_empty());
        // A new list is a change, whatever it holds.
        assert_eq!(
            store.set(|state| state.names = Shared::default()),
            [SampleField::Names]
        );
        assert_eq!(
            *heard.borrow(),
            [(true, vec![SampleField::Open]), (true, vec![SampleField::Names])]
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
        store.set(|state| state.open = true);
        assert_eq!(*store.get().names, ["a"]);
        assert!(store.get().open);
    }
}
