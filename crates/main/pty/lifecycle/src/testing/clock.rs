//! A clock a test moves by hand.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::{Clock, Timers};

/// It starts at 1970, as the recorder's does.
#[derive(Default)]
pub struct ManualClock {
    start_ms: u64,
    elapsed: Cell<Duration>,
}

impl Clock for ManualClock {
    fn now_ms(&self) -> f64 {
        let start = Duration::from_millis(self.start_ms);
        ((start + self.elapsed.get()).as_secs_f64() * 1000.0).round()
    }

    fn elapsed(&self) -> Duration {
        self.elapsed.get()
    }
}

impl ManualClock {
    /// The timers and the clock they run by.
    pub fn with_timers() -> (Rc<Self>, Rc<Timers>) {
        Self::with_timers_from(0)
    }

    /// The same, for a clock that starts this long after 1970.
    pub fn with_timers_from(start_ms: u64) -> (Rc<Self>, Rc<Timers>) {
        let clock = Rc::new(Self {
            start_ms,
            ..Self::default()
        });
        let timers = Rc::new(Timers::new(clock.clone()));
        (clock, timers)
    }

    pub fn milliseconds(&self) -> u128 {
        self.elapsed.get().as_millis()
    }

    /// Lets the time pass, and stops at each timer on the way.
    pub fn advance(&self, timers: &Timers, milliseconds: u64) {
        let end = self.elapsed.get() + Duration::from_millis(milliseconds);
        while let Some(deadline) = timers.next_deadline().filter(|deadline| *deadline <= end) {
            self.elapsed.set(deadline.max(self.elapsed.get()));
            timers.run_due();
        }
        self.elapsed.set(end);
    }
}
