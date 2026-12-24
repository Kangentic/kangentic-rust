//! What the app writes down about itself, and what it measures of itself and of the computer.
//!
//! What the original keeps in module variables is a struct here, which the app makes once and shares.
//!
//! - [`project_log`] says which project the work now running is about, for the log lines it writes.
//! - [`descriptor_table`] watches how many files the process holds open.
//! - [`linux_gpu_zygote`] says whether the process that starts the GPU process on Linux still lives.
//! - [`renderer_recovery`] decides whether a window whose page died is loaded again.
//! - [`sqlite_busy`] says who held the database when a write had to wait too long.
//!
//! `source-map-resolver.ts` hands every record back as it got it, so nothing of it is left here.

pub mod debug_dump;
pub mod descriptor_table;
pub mod linux_gpu_zygote;
pub mod project_log;
pub mod renderer_recovery;
pub mod sqlite_busy;
pub mod stream_error;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
