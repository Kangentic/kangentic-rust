//! Tells of a task whose agent takes long to start.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::runtime::Handle;

use crate::timers::Timers;

const STALL_THRESHOLD_MS: i64 = 8000;

type OnStall = Box<dyn Fn(&str) + Send + Sync>;

struct Shared {
    on_stall: OnStall,
    /// `None` once it is disposed.
    timers: Mutex<Option<Timers<String>>>,
}

impl Shared {
    fn timers(&self) -> MutexGuard<'_, Option<Timers<String>>> {
        self.timers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Counts the whole time a task prepares, through every step of it.
///
/// Subscribe [`Self::transition`] to `onSpawnProgressTransition`.
pub struct SpawnStallWatcher(Arc<Shared>);

impl SpawnStallWatcher {
    #[must_use]
    pub fn new(runtime: Handle, on_stall: OnStall) -> Self {
        Self(Arc::new(Shared {
            on_stall,
            timers: Mutex::new(Some(Timers::new(runtime))),
        }))
    }

    /// A task began to prepare, or stopped.
    pub fn transition(&self, task_id: &str, is_preparing: bool) {
        let mut timers = self.0.timers();
        let Some(timers) = &mut *timers else { return };
        let task_id = task_id.to_owned();
        if !is_preparing {
            timers.clear(&task_id);
            return;
        }
        if timers.is_armed(&task_id) {
            return;
        }
        let shared = Arc::downgrade(&self.0);
        timers.arm(task_id.clone(), STALL_THRESHOLD_MS, move |timer| {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let counts = shared
                .timers()
                .as_mut()
                .is_some_and(|timers| timers.take(&task_id, timer));
            if counts {
                (shared.on_stall)(&task_id);
            }
        });
    }

    pub fn dispose(&self) {
        *self.0.timers() = None;
    }
}
