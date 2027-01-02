//! The port against the recordings of the original.

mod agent;
mod app;
mod boards;
mod engine;
mod format;
mod landed;
mod rules;
mod screens;
mod service;
mod small;
mod turns;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::{Clock, Timers};
use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

/// A clock that stands still until a test moves it.
#[derive(Default)]
struct TestClock(Cell<f64>);

impl Clock for TestClock {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }

    fn elapsed(&self) -> Duration {
        whole_milliseconds(self.0.get())
    }
}

/// Exact, so that a timer is due at its own time and not a little after it.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a test's times are whole milliseconds"
)]
fn whole_milliseconds(time: f64) -> Duration {
    Duration::from_millis(time as u64)
}

/// Timers on a clock that starts at zero.
fn timers() -> (Rc<Timers>, Rc<TestClock>) {
    let clock = Rc::new(TestClock::default());
    (Rc::new(Timers::new(clock.clone())), clock)
}
