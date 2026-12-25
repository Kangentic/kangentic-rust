//! The search worker, as `src/main/retrieval/` has it: the process that reads and writes the search index.
//!
//! - [`archive`] keeps the conversations after the agents delete their own files.
//! - [`conversation`] cuts the conversations into pieces, and keeps what each turn used.
//! - [`graph`] places the conversations on a map by what they are about, and names its regions.
//! - [`worker`] answers what the app asks, and does the long work in short steps. Its `process` is what the program
//!   that becomes the worker runs.
//! - [`launcher`] starts that program for the app.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod agents;
pub mod archive;
pub mod conversation;
pub mod error;
pub mod graph;
mod js_math;
mod json;
pub mod launcher;
pub mod worker;

/// A panic elsewhere does not lose what the lock holds.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
