//! What every agent adapter shares, first half: finding an agent's CLI, building the command that starts it,
//! its hooks, one-shot runs of it, and the processes heavy work runs in.
//!
//! Each module below is one file of the original, under the folder it is in there. What reaches outside goes
//! through a trait, such as [`files::Files`] for the disk.
//!
//! The original reads `process.platform`. A function here takes a [`Platform`], and the app passes
//! [`Platform::current`].

pub mod agent;
pub mod clock;
pub mod files;
pub mod js;
pub mod js_regex;
pub mod node_path;
pub mod platform;
pub mod process;
pub mod shared;
pub mod telemetry;
pub mod text_decoder;
mod text_enum;
pub mod utility_process;

pub use platform::Platform;

use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`lock`] for a value many read.
pub(crate) fn read<T>(value: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    value.read().unwrap_or_else(PoisonError::into_inner)
}

/// [`lock`] for a value many read, to change it.
pub(crate) fn write<T>(value: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    value.write().unwrap_or_else(PoisonError::into_inner)
}

/// A pattern of the original, which is a constant.
pub(crate) fn pattern(source: &str) -> regex::Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    regex::Regex::new(source).expect("a pattern in the source is valid")
}
