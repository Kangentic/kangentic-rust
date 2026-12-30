//! A state the core owns and every window copies.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::value::{RawValue, to_raw_value};
use tokio::sync::broadcast;

use crate::message::Topic;

/// Changes a window may fall behind by before it is sent the whole state again.
const CHANGES_KEPT: usize = 1024;

/// The one copy of a state that is true. It changes only through [`change`](Self::change), which
/// numbers each change and pushes it to every window in the same order.
pub struct SharedState<T: Topic> {
    current: Mutex<Current<T>>,
    changes: broadcast::Sender<Published>,
}

struct Current<T: Topic> {
    revision: u64,
    state: T::State,
}

#[derive(Clone)]
pub(crate) enum Published {
    Change {
        revision: u64,
        change: Arc<RawValue>,
    },
    /// A change that could not be written as JSON, or an edit that panicked halfway. The windows get the
    /// whole state instead.
    Unwritable,
}

/// A state as of one revision, and every change after it.
pub(crate) struct Joined {
    pub revision: u64,
    pub state: Box<RawValue>,
    pub changes: broadcast::Receiver<Published>,
}

impl<T: Topic> SharedState<T> {
    #[must_use]
    pub fn new(state: T::State) -> Self {
        Self {
            current: Mutex::new(Current { revision: 0, state }),
            changes: broadcast::Sender::new(CHANGES_KEPT),
        }
    }

    /// Change the state, and return with the change exactly what changed. Both happen under one lock,
    /// so no window can see one without the other. Do no slow work in `edit`.
    pub fn change<R>(&self, edit: impl FnOnce(&mut T::State) -> (Vec<T::Change>, R)) -> R {
        let mut current = self.lock();
        let _unfinished = Unfinished(&self.changes);
        let (changes, result) = edit(&mut current.state);
        // A window that joins needs the lock, so none can come before this has ended.
        let is_followed = self.is_followed();
        for change in changes {
            current.revision += 1;
            if !is_followed {
                continue;
            }
            let published = match to_raw_value(&change) {
                Ok(change) => Published::Change {
                    revision: current.revision,
                    change: change.into(),
                },
                Err(_) => Published::Unwritable,
            };
            // It fails when the last window has gone since, which is fine.
            let _ = self.changes.send(published);
        }
        result
    }

    /// Read the state.
    pub fn read<R>(&self, look: impl FnOnce(&T::State) -> R) -> R {
        look(&self.lock().state)
    }

    /// Whether any window follows it now.
    #[must_use]
    pub fn is_followed(&self) -> bool {
        self.changes.receiver_count() > 0
    }

    fn lock(&self) -> MutexGuard<'_, Current<T>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tells the windows when an edit panics, because it may have changed the state by then. Dropped before
/// the lock is let go of.
struct Unfinished<'state>(&'state broadcast::Sender<Published>);

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.0.send(Published::Unwritable);
        }
    }
}

/// A [`SharedState`] of any topic, as the server holds it.
pub(crate) trait AnyState: Send + Sync {
    fn join(&self) -> Result<Joined, serde_json::Error>;
}

impl<T: Topic> AnyState for SharedState<T> {
    fn join(&self) -> Result<Joined, serde_json::Error> {
        // Under the lock, so that no change falls between the state and the first change after it.
        let current = self.lock();
        Ok(Joined {
            revision: current.revision,
            state: to_raw_value(&current.state)?,
            changes: self.changes.subscribe(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter;
    impl Topic for Counter {
        const NAME: &'static str = "counter";
        type State = u32;
        type Change = u32;
    }

    #[test]
    fn a_join_holds_everything_before_it_and_gets_everything_after() {
        let counter = SharedState::<Counter>::new(0);
        let add = |amount: u32| {
            counter.change(|state| {
                *state += amount;
                (vec![amount], ())
            });
        };
        add(1);
        add(2);
        let mut joined = counter.join().unwrap();
        assert_eq!((joined.revision, joined.state.get()), (2, "3"));
        add(4);
        let Published::Change { revision, change } = joined.changes.try_recv().unwrap() else {
            panic!("a number can always be written");
        };
        assert_eq!((revision, change.get()), (3, "4"));
        assert_eq!(counter.read(|state| *state), 7);
    }

    /// JSON takes no pair as a key.
    struct Unwritten;
    impl Topic for Unwritten {
        const NAME: &'static str = "unwritten";
        type State = u32;
        type Change = std::collections::BTreeMap<(u8, u8), u8>;
    }

    #[test]
    fn a_change_that_cannot_be_written_sends_the_windows_the_whole_state() {
        let shared = SharedState::<Unwritten>::new(1);
        let mut joined = shared.join().unwrap();
        shared.change(|state| {
            *state = 2;
            (vec![[((1, 2), 3)].into()], ())
        });
        assert!(matches!(
            joined.changes.try_recv(),
            Ok(Published::Unwritable)
        ));
        assert_eq!(shared.join().unwrap().state.get(), "2");
    }

    #[test]
    fn is_followed_while_somebody_hears_it() {
        let counter = SharedState::<Counter>::new(0);
        assert!(!counter.is_followed());
        let joined = counter.join().unwrap();
        assert!(counter.is_followed());
        drop(joined);
        assert!(!counter.is_followed());
    }

    #[test]
    fn an_edit_that_panics_halfway_sends_the_windows_the_whole_state() {
        let counter = SharedState::<Counter>::new(1);
        let mut joined = counter.join().unwrap();
        let edit = std::panic::AssertUnwindSafe(|| {
            counter.change(|state| -> (Vec<u32>, ()) {
                *state = 2;
                panic!("on purpose");
            });
        });
        assert!(std::panic::catch_unwind(edit).is_err());
        assert!(matches!(
            joined.changes.try_recv(),
            Ok(Published::Unwritable)
        ));
        assert_eq!(counter.join().unwrap().state.get(), "2");
    }
}
