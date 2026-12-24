//! What JavaScript does and Rust does not, beyond what `shared-domain` has.

use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use kangentic_shared_domain::js;
use regex::Regex;

/// `new Date(0).toISOString()`
pub(crate) const EPOCH: &str = "1970-01-01T00:00:00.000Z";

/// `new Date(milliseconds).toISOString()`. `None` for a date past the last one there is.
pub(crate) fn to_iso_string(milliseconds: i64) -> Option<String> {
    Timestamp::from_millisecond(milliseconds)
        .ok()
        .map(js::to_iso_string)
}

/// A pattern of the original, which is a constant.
pub(crate) fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}

/// Locks, also after a thread panicked while it held the lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
