//! A state the core owns and every window copies.

use std::sync::{Mutex, MutexGuard, PoisonError};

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
        change: Box<RawValue>,
    },
    /// A change that could not be written as JSON. The windows get the whole state instead.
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
        Self::keeping(state, CHANGES_KEPT)
    }

    fn keeping(state: T::State, changes_kept: usize) -> Self {
        Self {
            current: Mutex::new(Current { revision: 0, state }),
            changes: broadcast::Sender::new(changes_kept),
        }
    }

    /// Change the state, and return with the change exactly what changed. Both happen under one lock,
    /// so no window can see one without the other. Do no slow work in `edit`.
    pub fn change<R>(&self, edit: impl FnOnce(&mut T::State) -> (Vec<T::Change>, R)) -> R {
        let mut current = self.lock();
        let (changes, result) = edit(&mut current.state);
        for change in changes {
            current.revision += 1;
            let published = match to_raw_value(&change) {
                Ok(change) => Published::Change {
                    revision: current.revision,
                    change,
                },
                Err(_) => Published::Unwritable,
            };
            // It fails when no window follows, which is fine.
            let _ = self.changes.send(published);
        }
        result
    }

    /// Read the state.
    pub fn read<R>(&self, look: impl FnOnce(&T::State) -> R) -> R {
        look(&self.lock().state)
    }

    fn lock(&self) -> MutexGuard<'_, Current<T>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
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
}
