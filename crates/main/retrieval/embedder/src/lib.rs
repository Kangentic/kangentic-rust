//! Search by meaning, as Kangentic 0.74.0 has it.
//!
//! - [`task`], [`change`], [`commit`] and [`code`] are what the index holds beside the conversations.
//! - [`sweep`] is what keeps them in step with where they come from, and [`branch`] what it asks git.
//! - [`summary`] is what an agent writes about each finished task, for the search.
//! - [`embedder`] turns text into vectors, in a worker of its own.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod branch;
pub mod change;
mod chunk;
pub mod code;
pub mod commit;
pub mod embedder;
pub mod summary;
pub mod sweep;
pub mod task;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
