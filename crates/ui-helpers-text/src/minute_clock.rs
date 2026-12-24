//! The minute it is, for screens that say how long ago something was. They all tick together.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_helpers_board::page::Clock;

use crate::page::{TimerId, Timers};
use crate::registration::{Listeners, Registration};

const MINUTE_MS: i64 = 60 * 1000;

pub struct MinuteClock {
    clock: Rc<dyn Clock>,
    timers: Rc<dyn Timers>,
    timer: Cell<Option<TimerId>>,
    listeners: Listeners,
}

impl MinuteClock {
    /// The page has one of these.
    #[must_use]
    pub fn new(clock: Rc<dyn Clock>, timers: Rc<dyn Timers>) -> Rc<Self> {
        Rc::new(Self {
            clock,
            timers,
            timer: Cell::new(None),
            listeners: Listeners::default(),
        })
    }

    /// The start of this minute, in milliseconds since 1970.
    #[must_use]
    pub fn minute_now(&self) -> i64 {
        self.clock.now().div_euclid(MINUTE_MS) * MINUTE_MS
    }

    /// Calls `listener` as each minute begins.
    pub fn subscribe(self: &Rc<Self>, listener: impl Fn() + 'static) -> Registration {
        if self.listeners.is_empty() {
            self.schedule_next_tick();
        }
        let place = self.listeners.add(listener);
        let clock = Rc::clone(self);
        Registration::new(move || {
            drop(place);
            if clock.listeners.is_empty()
                && let Some(timer) = clock.timer.take()
            {
                clock.timers.clear_timeout(timer);
            }
        })
    }

    // As in the original, the clock goes on when the last listener leaves during a tick.
    fn schedule_next_tick(self: &Rc<Self>) {
        let until_next_minute = MINUTE_MS - self.clock.now().rem_euclid(MINUTE_MS);
        let clock = Rc::clone(self);
        let tick = move || {
            clock.listeners.call_live();
            clock.schedule_next_tick();
        };
        #[expect(clippy::cast_precision_loss, reason = "at most a minute")]
        let delay = until_next_minute as f64;
        self.timer
            .set(Some(self.timers.set_timeout(delay, Box::new(tick))));
    }
}
