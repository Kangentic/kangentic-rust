//! What JavaScript does and Rust does not, beyond what `shared-domain` has.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::error::{BoardError, DefectKind};

pub use crate::js::{pattern, to_iso_string, to_number};

/// `new Date(0).toISOString()`
pub const EPOCH: &str = "1970-01-01T00:00:00.000Z";

/// JavaScript's `.`, which stops at every end of a line.
pub const ANY: &str = r"[^\n\r\u{2028}\u{2029}]";

/// What `toISOString()` throws for a date that is none.
pub fn invalid_time() -> BoardError {
    BoardError::Defect {
        kind: DefectKind::Range,
        message: "Invalid time value".to_owned(),
    }
}

/// Locks, also after a thread panicked while it held the lock.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
