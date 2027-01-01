//! How long a spinner waits before it shows. Waits that follow each other closely count as one, so a screen that
//! loads in three steps shows its spinner once, 200 ms after the first.
//!
//! Every time here is in milliseconds on one clock, which the caller reads.

use std::cell::Cell;
use std::rc::Rc;

pub const SPINNER_WAIT_MS: f64 = 200.0;
/// The longest pause between two waits of one streak.
pub const SPINNER_STREAK_GAP_MS: f64 = 50.0;

#[derive(Debug, Default)]
pub struct SpinnerWaits {
    active_count: Cell<u32>,
    streak_started_at_ms: Cell<Option<f64>>,
    last_ended_at_ms: Cell<f64>,
}

impl SpinnerWaits {
    /// The one the page shares.
    #[must_use]
    pub fn page() -> Rc<Self> {
        thread_local! {
            static PAGE: Rc<SpinnerWaits> = Rc::default();
        }
        PAGE.with(Rc::clone)
    }

    fn joinable_streak_start_ms(&self, now_ms: f64) -> Option<f64> {
        let is_joinable = self.active_count.get() > 0
            || now_ms - self.last_ended_at_ms.get() <= SPINNER_STREAK_GAP_MS;
        self.streak_started_at_ms.get().filter(|_| is_joinable)
    }

    /// How long a spinner that mounts now still waits.
    #[must_use]
    pub fn remaining_ms(&self, now_ms: f64) -> f64 {
        let started_at_ms = self.joinable_streak_start_ms(now_ms);
        started_at_ms.map_or(SPINNER_WAIT_MS, |started_at_ms| {
            (SPINNER_WAIT_MS - (now_ms - started_at_ms)).max(0.0)
        })
    }

    /// Begins a wait, and gives how long its spinner stays hidden.
    #[must_use]
    pub fn begin(&self, now_ms: f64) -> f64 {
        if self.joinable_streak_start_ms(now_ms).is_none() {
            self.streak_started_at_ms.set(Some(now_ms));
        }
        self.active_count.set(self.active_count.get() + 1);
        self.remaining_ms(now_ms)
    }

    pub fn end(&self, now_ms: f64) {
        self.active_count
            .set(self.active_count.get().saturating_sub(1));
        if self.active_count.get() == 0 {
            self.last_ended_at_ms.set(now_ms);
        }
    }
}
