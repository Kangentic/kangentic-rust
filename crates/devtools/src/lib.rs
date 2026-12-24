//! The local server that lets an agent inspect the running app.
//!
//! Development builds only. The app takes this crate as an optional dependency that a packaged build leaves
//! out, and nothing here is behind a setting.
//!
//! - [`preview`] finds the previews that run, by the file each one writes.
//! - [`terminal`] reads how wide an agent draws, and keeps the trace of the terminals on disk.
//! - [`spawn_tracer`] times every start of a program.
//!
//! Three originals leave nothing here. `cdp.ts` and `screenshot.ts` hand a window's page to the driver, and
//! here `PageDriver` of `kangentic-browser-driver` is the driver of one page. `simulate-low-memory.ts`
//! registers a message that calls one function, and here the message `SimulateLowMemory` is a type the app
//! answers.

pub mod preview;
pub mod spawn_tracer;
pub mod terminal;
#[cfg(test)]
mod testing;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
