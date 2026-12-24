//! What every store here is made of: a state with named fields, and a handle for its actions.

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use crate::{Running, State, Store};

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
                    $($name: $crate::handle::initial!($($initial)?),)+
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
macro_rules! initial {
    () => {
        Default::default()
    };
    ($initial:expr) => {
        $initial
    };
}

/// Writes the handle of a store: its state, the window it asks, what it remembers besides the state, and the
/// other stores it calls.
macro_rules! handle {
    ($(#[$meta:meta])* $handle:ident: $state:ident, $fields:ident, $window:ident, $memory:ty) => {
        $crate::handle::handle! { @shape $(#[$meta])* $handle: $state, $fields, $window, $memory, () }

        impl $handle {
            #[must_use]
            pub fn new(store: $crate::Store<$state>, window: std::rc::Rc<dyn $window>) -> Self {
                Self::of(store, window, ())
            }
        }
    };
    ($(#[$meta:meta])* $handle:ident: $state:ident, $fields:ident, $window:ident, $memory:ty, $others:ty) => {
        $crate::handle::handle! { @shape $(#[$meta])* $handle: $state, $fields, $window, $memory, $others }

        impl $handle {
            #[must_use]
            pub fn new(store: $crate::Store<$state>, window: std::rc::Rc<dyn $window>, others: $others) -> Self {
                Self::of(store, window, others)
            }

            fn others(&self) -> &$others {
                &self.0.others
            }
        }
    };
    (@shape $(#[$meta:meta])* $handle:ident: $state:ident, $fields:ident, $window:ident, $memory:ty, $others:ty) => {
        $(#[$meta])*
        #[derive(Clone)]
        pub struct $handle(std::rc::Rc<$crate::handle::Parts<$state, dyn $window, $memory, $others>>);

        impl $handle {
            fn of(store: $crate::Store<$state>, window: std::rc::Rc<dyn $window>, others: $others) -> Self {
                Self(std::rc::Rc::new($crate::handle::Parts {
                    store,
                    window,
                    memory: Default::default(),
                    others,
                }))
            }

            #[must_use]
            pub fn store(&self) -> &$crate::Store<$state> {
                &self.0.store
            }

            /// The state as it is now.
            #[must_use]
            pub fn get(&self) -> std::rc::Rc<$state> {
                self.0.store.get()
            }

            /// Changes the state, and gives back what changed.
            pub fn set(&self, change: impl FnOnce(&mut $state)) -> Vec<$fields> {
                self.0.store.set(change)
            }

            fn window(&self) -> &dyn $window {
                &*self.0.window
            }

            #[allow(dead_code, reason = "a store whose actions wait for nothing has no use for it")]
            fn start<T: 'static>(
                &self,
                work: impl std::future::Future<Output = T> + 'static,
            ) -> $crate::Running<T> {
                $crate::start(|rest| self.window().spawn(rest), work)
            }
        }
    };
}
pub(crate) use {handle, initial, state};

pub(crate) struct Parts<S: State, W: ?Sized, M, O> {
    pub store: Store<S>,
    pub window: Rc<W>,
    pub memory: M,
    pub others: O,
}

/// Counts the calls of one kind, so that an answer that comes after a newer call's can be told.
#[derive(Default)]
pub(crate) struct Latest(Cell<u64>);

impl Latest {
    pub fn next(&self) -> u64 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }

    pub fn is(&self, call: u64) -> bool {
        self.0.get() == call
    }
}

/// Waits for two actions that run already. When one fails, that error is the result at once, and the other
/// goes on alone, as with `Promise.all`.
pub(crate) async fn both<A, B>(
    first: Running<Result<A, CaughtError>>,
    second: Running<Result<B, CaughtError>>,
) -> Result<(A, B), CaughtError> {
    futures_util::future::try_join(first, second).await
}

/// Goes on when the code that runs now is over, as `queueMicrotask` does.
pub(crate) async fn after_this_moment() {
    struct Once(bool);
    impl Future for Once {
        type Output = ();

        fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
            if std::mem::replace(&mut self.0, true) {
                return Poll::Ready(());
            }
            context.waker().wake_by_ref();
            Poll::Pending
        }
    }
    Once(false).await;
}
