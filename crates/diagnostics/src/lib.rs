//! What the app writes down about itself, and what it measures of itself and of the computer.
//!
//! What the original keeps in module variables is a struct here, which the app makes once and shares.
//!
//! - [`project_log`] says which project the work now running is about, for the log lines it writes.
//! - [`event_loop_lag`] times the work that holds a loop. [`span_layer`] does it for a trace span.
//! - [`round_trip_probe`] times a key from the terminals' process to the agent and back.
//! - [`spawn_caller`] names the function that wanted a program started.
//! - [`append_queue`] adds lines to log files. [`log_mirror`] and [`ipc_recorder`] write through it.
//! - [`descriptor_table`] watches how many files the process holds open.
//! - [`linux_gpu_zygote`] says whether the process that starts the GPU process on Linux still lives.
//! - [`renderer_recovery`] decides whether a window whose page died is loaded again.
//! - [`sqlite_busy`] says who held the database when a write had to wait too long.
//!
//! Two originals leave nothing here. `source-map-resolver.ts` hands every record back as it got it.
//! `thread-cpu-profile.ts` asks V8 for a profile of the thread, and there is no V8.

pub mod append_queue;
pub mod clock;
pub mod debug_dump;
mod delay_histogram;
pub mod descriptor_table;
pub mod event_loop_lag;
pub mod ipc_recorder;
pub mod linux_gpu_zygote;
pub mod log_mirror;
pub mod project_log;
pub mod renderer_recovery;
pub mod round_trip_probe;
pub mod span_layer;
pub mod spawn_caller;
pub mod sqlite_busy;
pub mod stream_error;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
