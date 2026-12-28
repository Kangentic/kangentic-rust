use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks state that no caller holds across an `.await`. A panic elsewhere does not make it unusable.
pub(crate) fn lock<Value: ?Sized>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
