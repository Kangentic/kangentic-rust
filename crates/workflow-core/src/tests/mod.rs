//! The port against the recordings of the original.

mod format;
mod rules;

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
        Duration::from_secs_f64(self.0.get() / 1000.0)
    }
}

/// Timers on a clock that starts at zero.
fn timers() -> (Rc<Timers>, Rc<TestClock>) {
    let clock = Rc::new(TestClock::default());
    (Rc::new(Timers::new(clock.clone())), clock)
}
