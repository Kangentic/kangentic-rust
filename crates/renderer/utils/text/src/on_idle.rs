//! Work that can wait until the window has nothing to do.

use crate::page::{IdleCallbacks, Timers};

/// Runs `run` when the window is idle. A page without `requestIdleCallback`, as in macOS's own browser engine, has
/// no `idle` and runs it a millisecond later.
pub fn on_idle(
    idle: Option<&dyn IdleCallbacks>,
    timers: &dyn Timers,
    run: impl FnOnce() + 'static,
) {
    match idle {
        Some(idle) => idle.request_idle_callback(Box::new(run)),
        None => {
            timers.set_timeout(1.0, Box::new(run));
        }
    }
}
