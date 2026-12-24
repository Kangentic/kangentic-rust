//! Locks that outlive a panic: the state behind them is a map, which is whole after every step.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub fn lock<Value: ?Sized>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
