//! The two clocks a measurement needs: the time of day, and one that only goes forward.

use std::time::Instant;

use jiff::Timestamp;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_shared_domain::js;

/// The clocks of one process.
pub trait MeasuringClock: Send + Sync {
    /// `Date.now()`
    fn now_ms(&self) -> i64;

    /// `performance.now()`: milliseconds since some fixed moment, which no change of the time of day moves.
    fn elapsed_ms(&self) -> f64;
}

/// The computer's own clocks.
pub struct SystemMeasuringClock {
    started: Instant,
}

impl Default for SystemMeasuringClock {
    fn default() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl MeasuringClock for SystemMeasuringClock {
    fn now_ms(&self) -> i64 {
        SystemClock.now_ms()
    }

    fn elapsed_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1_000.0
    }
}

/// `new Date(ms).toISOString()`. A time no calendar has gives an empty text, where the original throws.
pub(crate) fn iso_string(now_ms: i64) -> String {
    Timestamp::from_millisecond(now_ms).map_or_else(|_| String::new(), js::to_iso_string)
}
