//! Locks that outlive a panic: the state behind them is a map, which is whole after every step.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub fn lock<Value: ?Sized>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `run` answers, or nothing when it panics. The original catches what its handlers throw, so one that
/// fails costs nobody else anything.
pub fn caught<Output>(run: impl FnOnce() -> Output) -> Option<Output> {
    catch_unwind(AssertUnwindSafe(run)).ok()
}

/// Calls a handler. `which` names it in the log when it fails.
pub fn guarded(which: &str, run: impl FnOnce()) {
    if caught(run).is_none() {
        tracing::warn!("{which} failed");
    }
}
