//! Work about one file, one after the other.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Nothing here panics while it holds a lock and leaves half a change.
pub(crate) fn locked<Held: ?Sized>(mutex: &Mutex<Held>) -> MutexGuard<'_, Held> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One lock for each key somebody works on.
#[derive(Debug, Default)]
pub(crate) struct Turns(Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl Turns {
    /// Waits until nobody else works on `key`, then does the work.
    pub(crate) fn take<Answer>(&self, key: &str, work: impl FnOnce() -> Answer) -> Answer {
        let turn = Arc::clone(locked(&self.0).entry(key.to_owned()).or_default());
        let answer = {
            let _turn = locked(&turn);
            work()
        };
        let mut turns = locked(&self.0);
        // Only this call and the map hold it, so nobody waits.
        if Arc::strong_count(&turn) == 2 {
            turns.remove(key);
        }
        answer
    }
}
