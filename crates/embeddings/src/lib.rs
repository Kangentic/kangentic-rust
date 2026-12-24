//! Search by meaning, as Kangentic 0.74.0 has it.
//!
//! - [`task`], [`change`], [`commit`] and [`code`] are what the index holds beside the conversations.
//! - [`embedder`] turns text into vectors, in a worker of its own.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod change;
mod chunk;
pub mod code;
pub mod commit;
pub mod embedder;
pub mod task;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
