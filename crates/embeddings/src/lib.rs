//! Search by meaning, as Kangentic 0.74.0 has it.
//!
//! - [`embedder`] turns text into vectors, in a worker of its own.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod embedder;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
