//! When the app last had the user's attention.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// A focus this soon after a blur is the focus going from one of the app's windows to another.
const WINDOW_HANDOFF_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60_000;

#[derive(Debug, Default)]
pub struct FocusClock {
    times: Mutex<Times>,
}

#[derive(Debug, Default)]
struct Times {
    last_blur_at: Option<i64>,
    last_focus_at: Option<i64>,
}

const fn elapsed_bucket(elapsed: i64) -> &'static str {
    if elapsed < MINUTE_MS {
        "<1m"
    } else if elapsed < 5 * MINUTE_MS {
        "1-5m"
    } else if elapsed < 30 * MINUTE_MS {
        "5-30m"
    } else {
        "30m+"
    }
}

impl FocusClock {
    fn times(&self) -> MutexGuard<'_, Times> {
        self.times.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn note_blur(&self, now: i64) {
        self.times().last_blur_at = Some(now);
    }

    pub fn note_focus(&self, now: i64) {
        let mut times = self.times();
        let hand_off = matches!(
            (times.last_focus_at, times.last_blur_at),
            (Some(focus), Some(blur)) if blur >= focus && now - blur < WINDOW_HANDOFF_MS
        );
        if !hand_off {
            times.last_focus_at = Some(now);
        }
    }

    #[must_use]
    pub fn last_blur_at(&self) -> Option<i64> {
        self.times().last_blur_at
    }

    /// How long the app has had the focus. `focused_now` is `None` when that cannot be read.
    #[must_use]
    pub fn focused_for_bucket(&self, now: i64, focused_now: Option<bool>) -> &'static str {
        match focused_now {
            None => "unknown",
            Some(false) => "background",
            Some(true) => self
                .times()
                .last_focus_at
                .map_or("unknown", |at| elapsed_bucket(now - at)),
        }
    }

    /// How long the app has been in the background.
    #[must_use]
    pub fn background_for_bucket(&self, now: i64, focused_now: Option<bool>) -> &'static str {
        match focused_now {
            None => "unknown",
            Some(true) => "focused",
            Some(false) => self
                .times()
                .last_blur_at
                .map_or("never", |at| elapsed_bucket(now - at)),
        }
    }
}
