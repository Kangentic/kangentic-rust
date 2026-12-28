//! The search worker, as `src/main/retrieval/` has it: the process that reads and writes the search index.
//!
//! - [`archive`] keeps the conversations after the agents delete their own files.
//! - [`conversation`] cuts the conversations into pieces, and keeps what each turn used.
//! - [`graph`] places the conversations on a map by what they are about, and names its regions.
//! - [`worker`] answers what the app asks, and does the long work in short steps. Its `process` is what the program
//!   that becomes the worker runs.
//! - [`launcher`] starts that program for the app.

use std::sync::{Mutex, MutexGuard, PoisonError};

use sha1::{Digest as _, Sha1};

pub mod agents;
pub mod archive;
pub mod conversation;
pub mod error;
pub mod graph;
mod js_math;
mod json;
pub mod launcher;
pub mod worker;

/// The SHA-1 of all the parts together, as hex.
pub(crate) fn sha1_hex<Part: AsRef<[u8]>>(parts: impl IntoIterator<Item = Part>) -> String {
    let hash = parts.into_iter().fold(Sha1::new(), Sha1::chain_update);
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A panic elsewhere does not lose what the lock holds.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
