//! `setTimeout` and `clearTimeout`, one timer per key.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep_until};

/// Names one arming of a timer. A timer that was cleared or armed again while its task waited for the
/// owner's lock finds its id gone, and does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TimerId(u64);

/// The timers of one owner, kept behind the owner's lock. They end when it is dropped.
pub(crate) struct Timers<Key> {
    runtime: Handle,
    armed: HashMap<Key, (TimerId, AbortHandle)>,
    next: u64,
}

impl<Key: Eq + Hash> Timers<Key> {
    pub(crate) fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            armed: HashMap::new(),
            next: 0,
        }
    }

    pub(crate) fn is_armed(&self, key: &Key) -> bool {
        self.armed.contains_key(key)
    }

    /// Runs `fire` after `delay_ms`, in place of the key's earlier timer. `fire` takes the owner's lock,
    /// and then asks [`Self::take`] whether it still counts.
    pub(crate) fn arm(
        &mut self,
        key: Key,
        delay_ms: i64,
        fire: impl FnOnce(TimerId) + Send + 'static,
    ) {
        let id = TimerId(self.next);
        self.next += 1;
        let due = Instant::now() + Duration::from_millis(u64::try_from(delay_ms).unwrap_or(0));
        let task = self.runtime.spawn(async move {
            sleep_until(due).await;
            fire(id);
        });
        if let Some((_, earlier)) = self.armed.insert(key, (id, task.abort_handle())) {
            earlier.abort();
        }
    }

    /// Whether this arming is still the key's timer. It is not armed afterwards.
    pub(crate) fn take(&mut self, key: &Key, id: TimerId) -> bool {
        let counts = self.armed.get(key).is_some_and(|(armed, _)| *armed == id);
        if counts {
            self.armed.remove(key);
        }
        counts
    }

    pub(crate) fn clear(&mut self, key: &Key) {
        if let Some((_, task)) = self.armed.remove(key) {
            task.abort();
        }
    }

    pub(crate) fn clear_all(&mut self) {
        for (_, (_, task)) in self.armed.drain() {
            task.abort();
        }
    }
}

impl<Key> Drop for Timers<Key> {
    fn drop(&mut self) {
        for (_, task) in self.armed.values() {
            task.abort();
        }
    }
}
