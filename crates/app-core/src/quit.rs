//! Whether the app quits, and what began it (`shutdown-state.ts`, `quit-cause.ts`, `shutdown-deadline.ts`). Below it are
//! the end of the sessions and the two ways out (`pty/shutdown/`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub use kangentic_analytics_push::analytics::run_uptime::QuitBy;
use kangentic_app_config::outside::ShutdownState;

use crate::lock;

pub mod app_parts;
pub mod clean_up;
pub mod exit_drain;
pub mod failsafe;
pub mod routes;
pub mod sessions;

/// How long a quit may take before the app is ended by force.
pub const HARD_SHUTDOWN_DEADLINE: Duration = Duration::from_millis(6000);

/// Set once, when the quit begins. Nothing takes it back.
#[derive(Debug, Default)]
pub struct ShutdownFlag(AtomicBool);

impl ShutdownFlag {
    /// `isShuttingDown()`
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// `setShuttingDown()`
    pub fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl ShutdownState for ShutdownFlag {
    fn is_shutting_down(&self) -> bool {
        self.is_set()
    }
}

/// What began this quit. It is the user's until an update or the system says otherwise, and the first to say so counts.
#[derive(Debug)]
pub struct QuitCause(Mutex<QuitBy>);

impl Default for QuitCause {
    fn default() -> Self {
        Self(Mutex::new(QuitBy::User))
    }
}

impl QuitCause {
    /// `noteQuitBy(by)`
    pub fn note(&self, by: QuitBy) {
        let mut noted = lock(&self.0);
        if *noted == QuitBy::User {
            *noted = by;
        }
    }

    /// `quitByNoted()`
    #[must_use]
    pub fn noted(&self) -> QuitBy {
        *lock(&self.0)
    }

    /// `resetQuitBy()`: an update that was to quit the app did not.
    pub fn reset(&self) {
        *lock(&self.0) = QuitBy::User;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn keeps_the_first_cause() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "quit-cause") {
            let cause = QuitCause::default();
            let mut seen = vec![cause.noted()];
            for step in case.argument::<Vec<String>>(0) {
                match QuitBy::from_text(&step) {
                    Some(by) => cause.note(by),
                    None => cause.reset(),
                }
                seen.push(cause.noted());
            }
            case.assert_returns(&seen);
        }
    }

    #[test]
    fn a_quit_is_not_taken_back() {
        let flag = ShutdownFlag::default();
        assert!(!flag.is_shutting_down());
        flag.set();
        assert!(flag.is_shutting_down());
    }
}
