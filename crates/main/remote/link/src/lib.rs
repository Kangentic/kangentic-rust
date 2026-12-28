//! The link between this computer and a remote host, for projects whose agents run there over SSH.
//!
//! - [`protocol`]: the frames, the stream that survives a dropped connection, and the messages.
//! - [`link`]: this computer's end.
//! - [`helper`]: the host's end, which runs on Linux only.
//!
//! The state machines do no input or output of their own. They take what happened and the time, and hand
//! back what to do, so a test drives them without a network, a process or a clock.

use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub mod connection;
pub mod error;
pub mod helper;
pub mod host_path;
pub mod json;
pub mod link;
pub mod node_error;
pub mod process;
pub mod protocol;
pub mod system_programs;
mod text;

/// A time in milliseconds since 1970, as `Date.now()` gives it.
///
/// The wall clock and not a steady one: after this computer slept, a link has to see at once that the host
/// has been silent for too long.
pub type Millis = u64;

/// Work whose result comes later.
pub type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Lock a mutex. A panic under it is the panic's own problem: nothing here leaves half a change behind.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long `setTimeout(work, Math.max(1, ms))` waits: Node takes a time past 32 bits as one millisecond.
pub(crate) fn timer_delay(ms: f64) -> Duration {
    const LONGEST_MS: f64 = 2_147_483_647.0;
    let ms = if (1.0..=LONGEST_MS).contains(&ms) {
        ms
    } else {
        1.0
    };
    Duration::from_secs_f64(ms / 1000.0)
}
