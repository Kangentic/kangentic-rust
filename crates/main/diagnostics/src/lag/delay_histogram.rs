//! `perf_hooks.monitorEventLoopDelay` at 1 ms: how long the loop really takes between two turns of a timer
//! that asks for one every millisecond.
//!
//! The original's numbers include the wait itself, so an idle loop shows about 1 ms, and about 16 ms on
//! Windows, whose timers tick that far apart. Node keeps them in buckets of three digits. The ones here are
//! exact, which is the same number once it is rounded to a tenth.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval};

use crate::clock::MeasuringClock;
use crate::lock;

/// How far apart the timer asks to be woken.
const RESOLUTION: Duration = Duration::from_millis(1);

/// Every wait since the last reset, in milliseconds.
#[derive(Default)]
pub(crate) struct DelayHistogram {
    last_turn: Option<f64>,
    waits: Vec<f64>,
}

/// What a histogram that holds something says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DelaySummary {
    pub count: usize,
    pub mean: f64,
    pub p50: f64,
    pub p99: f64,
    pub max: f64,
}

impl DelayHistogram {
    /// The timer woke. The first time after a reset only sets the start, so a block that follows a reset at
    /// once is not in the numbers. The original has the same gap.
    pub fn turn(&mut self, elapsed_ms: f64) {
        if let Some(last) = self.last_turn.replace(elapsed_ms)
            && elapsed_ms > last
        {
            self.waits.push(elapsed_ms - last);
        }
    }

    pub fn reset(&mut self) {
        self.last_turn = None;
        self.waits.clear();
    }

    pub fn summary(&self) -> Option<DelaySummary> {
        let mut sorted = self.waits.clone();
        sorted.sort_by(f64::total_cmp);
        let max = *sorted.last()?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "a window holds far fewer than 2^52 waits"
        )]
        let count = sorted.len() as f64;
        let percentile = |percent: f64| {
            // The rule of the library Node uses: the wait that many of all waits reach, rounded, at least one.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "between 0 and the number of waits"
            )]
            let rank = (percent / 100.0 * count + 0.5) as usize;
            sorted[rank.clamp(1, sorted.len()) - 1]
        };
        Some(DelaySummary {
            count: sorted.len(),
            mean: sorted.iter().sum::<f64>() / count,
            p50: percentile(50.0),
            p99: percentile(99.0),
            max,
        })
    }
}

/// Fills `histogram` from the tokio runtime this is called in, until the task is aborted.
pub(crate) fn watch_delay(
    histogram: Arc<Mutex<DelayHistogram>>,
    clock: Arc<dyn MeasuringClock>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut timer = interval(RESOLUTION);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            timer.tick().await;
            lock(&histogram).turn(clock.elapsed_ms());
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_right_after_a_reset_is_not_seen_and_a_later_one_is() {
        let mut histogram = DelayHistogram::default();
        assert_eq!(histogram.summary(), None);
        histogram.turn(10.0);
        assert_eq!(histogram.summary(), None);
        for turn in 11..=109 {
            histogram.turn(f64::from(turn));
        }
        histogram.turn(209.0);
        let summary = histogram.summary().unwrap();
        assert_eq!((summary.count, summary.max), (100, 100.0));
        assert_eq!((summary.p50, summary.p99), (1.0, 1.0));
        assert_eq!(summary.mean, 1.99);
        histogram.reset();
        histogram.turn(500.0);
        assert_eq!(histogram.summary(), None);
        histogram.turn(530.0);
        let summary = histogram.summary().unwrap();
        assert_eq!((summary.count, summary.p50, summary.p99), (1, 30.0, 30.0));
    }
}
