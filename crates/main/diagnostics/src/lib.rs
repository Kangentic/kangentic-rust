//! What the app writes down about itself, and what it measures of itself and of the computer.
//!
//! What the original keeps in module variables is a struct here, which the app makes once and shares.
//!
//! - [`install`] makes the parts that keep logs, crashes and messages. Start there.
//! - [`crash_capture`] writes a file for each crash. [`push_callback`] reports a page's listener that failed.
//! - [`project_log`] says which project the work now running is about, for the log lines it writes.
//! - [`event_loop_lag`] times the work that holds a loop. [`span_layer`] does it for a trace span.
//! - [`round_trip_probe`] times a key from the terminals' process to the agent and back.
//! - [`spawn_caller`] names the function that wanted a program started.
//! - [`append_queue`] adds lines to log files. [`log_mirror`] and [`ipc_recorder`] write through it.
//! - [`descriptor_table`] watches how many files the process holds open.
//! - [`linux_gpu_zygote`] says whether the process that starts the GPU process on Linux still lives.
//! - [`renderer_recovery`] decides whether a window whose page died is loaded again.
//! - [`gpu_health`] writes down how the GPU process failed, for the next start. [`webgl_availability`]
//!   says whether a page can draw with WebGL.
//! - [`host_memory`] reads the computer's memory once a minute. [`host_memory_census`] says who holds it
//!   when it runs low, and [`process_metrics`] what each process of the app uses. [`process_list`] finds them.
//! - `memory_pools`, on Linux only, keeps the core small while agents work.
//! - [`sqlite_busy`] says who held the database when a write had to wait too long.
//!
//! Two originals leave nothing here. `source-map-resolver.ts` hands every record back as it got it.
//! `thread-cpu-profile.ts` asks V8 for a profile of the thread, and there is no V8.

pub mod append_queue;
pub mod clock;
pub mod crash_capture;
pub mod debug_dump;
mod delay_histogram;
pub mod descriptor_table;
pub mod event_loop_lag;
pub mod gpu_health;
pub mod host_memory;
pub mod host_memory_census;
pub mod install;
pub mod ipc_recorder;
pub mod linux_gpu_zygote;
pub mod log_mirror;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub mod memory_pools;
pub mod process_list;
pub mod process_metrics;
pub mod project_log;
pub mod push_callback;
pub mod renderer_recovery;
pub mod round_trip_probe;
pub mod span_layer;
pub mod spawn_caller;
pub mod sqlite_busy;
pub mod stream_error;
pub mod webgl_availability;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does one reading of a timer. One that panics is logged and the next one comes, where the original catches
/// what its reading throws.
pub(crate) fn sampling_tick(source: &str, tick: impl FnOnce()) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(tick)) {
        let message = crash_capture::panic_message(&*panic);
        tracing::error!("[{source}] Sampling tick failed: {message}");
    }
}
