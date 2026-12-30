//! `setTimeout` and `clearTimeout`, one timer for each key.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::AbortHandle;

use crate::lock;

#[derive(Default)]
struct Armed {
    next: u64,
    by_key: HashMap<String, (u64, AbortHandle)>,
}

/// Timers by key, such as one for each host. They end with the last clone.
#[derive(Clone, Default)]
pub(crate) struct Timers(Arc<Mutex<Armed>>);

impl Timers {
    /// Runs `work` after `delay`, unless the timer is canceled or replaced before.
    pub fn arm(&self, key: &str, delay: Duration, work: impl FnOnce() + Send + 'static) {
        let mut armed = lock(&self.0);
        armed.next += 1;
        let id = armed.next;
        // Made here and not in the task: the wait starts now, whenever the task first runs.
        let wait = tokio::time::sleep(delay);
        let timers = Arc::downgrade(&self.0);
        let owned_key = key.to_owned();
        let task = tokio::spawn(async move {
            wait.await;
            let Some(timers) = timers.upgrade() else {
                return;
            };
            let is_due = {
                let mut armed = lock(&timers);
                let is_due = armed
                    .by_key
                    .get(&owned_key)
                    .is_some_and(|(armed_id, _)| *armed_id == id);
                if is_due {
                    armed.by_key.remove(&owned_key);
                }
                is_due
            };
            if is_due {
                work();
            }
        });
        if let Some((_, replaced)) = armed
            .by_key
            .insert(key.to_owned(), (id, task.abort_handle()))
        {
            replaced.abort();
        }
    }

    pub fn cancel(&self, key: &str) {
        if let Some((_, timer)) = lock(&self.0).by_key.remove(key) {
            timer.abort();
        }
    }

    pub fn cancel_all(&self) {
        for (_, (_, timer)) in lock(&self.0).by_key.drain() {
            timer.abort();
        }
    }

    pub fn is_armed(&self, key: &str) -> bool {
        lock(&self.0).by_key.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_timer_of_an_owner_that_is_gone_does_nothing() {
        let done = Arc::new(Mutex::new(false));
        let kept = done.clone();
        let timers = Timers::default();
        timers.arm("host", Duration::from_secs(1), move || *lock(&kept) = true);
        drop(timers);
        tokio::time::sleep(Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert!(!*lock(&done));
    }
}
