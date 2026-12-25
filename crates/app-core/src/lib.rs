//! How the app starts, updates itself and shuts down.
//!
//! **What was a global in the original is a value here.** The app makes one of each and hands the same one to everybody
//! who asks: [`quit::ShutdownFlag`], [`quit::QuitCause`], [`files::OpenReads`], [`start::StartupGate`] and so on.
//!
//! **Two kinds of parts.** The flags and the files are asked from any thread. What holds a timer or a session stays on
//! the main thread, with the [`Timers`](kangentic_activity_tracking::Timers) of that thread.

pub mod announcements;
pub mod files;
pub mod quit;
pub mod relaunch;
pub mod shell_env;
pub mod start;
pub mod updater;
pub mod web;
pub mod windows;
pub mod worktree_task;

#[cfg(test)]
mod testing;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value of a lock, also after a thread panicked while it held it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
