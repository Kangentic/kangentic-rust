//! Times a terminal's round trip in the process that holds the terminals: a key or a mouse report written to
//! a session, the first output that comes back, and the flush that sends it on.
//!
//! Only a development build records. A write outside a window costs one comparison.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::{is_single_keystroke, is_single_mouse_report};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

use crate::clock::MeasuringClock;
use crate::lag::delay_histogram::{DelayHistogram, watch_delay};
use crate::lag::event_loop_lag::rounded_tenth;
use crate::lock;

const EVENT_RING_SIZE: usize = 50_000;
const FLUSH_TIMER_RING_SIZE: usize = 20_000;
const MIN_ARM_MS: f64 = 100.0;
const MAX_ARM_MS: f64 = 120_000.0;

/// What happened to a session's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostRoundTripStage {
    /// Bytes for the session's terminal.
    Write,
    /// Output of the terminal.
    Data,
    /// Output sent on for a session on screen.
    Flush,
    /// The terminal was paused because its reader is behind.
    Pause,
}

/// One stage of one session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRoundTripEvent {
    pub at: Number,
    pub session_id: String,
    pub stage: HostRoundTripStage,
    /// UTF-16 units.
    pub chars: usize,
    /// A write that is exactly one mouse report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouse: Option<bool>,
    /// A write that is exactly one typed character or Backspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<bool>,
}

/// One run of the timer that flushes output, and how long it really waited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlushTimerSample {
    pub at: Number,
    pub session_id: String,
    pub requested_ms: Number,
    pub actual_ms: Number,
}

/// The delay of the loop over the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLoopDelaySummary {
    pub samples: usize,
    pub mean_ms: Number,
    pub p50_ms: Number,
    pub p99_ms: Number,
    pub max_ms: Number,
}

/// Everything a window holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRoundTripReading {
    pub armed_at: Option<Number>,
    pub armed_until: Number,
    pub now: Number,
    /// The time of day the other times count from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_origin: Option<Number>,
    pub events: Vec<HostRoundTripEvent>,
    pub flush_timers: Vec<FlushTimerSample>,
    pub event_loop_delay: Option<EventLoopDelaySummary>,
    pub dropped_events: u64,
}

/// When a window opened, and when it closes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmedWindow {
    pub armed_at: Number,
    pub armed_until: Number,
}

#[derive(Default)]
struct Window {
    armed_at: Option<f64>,
    armed_until: f64,
    events: Vec<HostRoundTripEvent>,
    flush_timers: Vec<FlushTimerSample>,
    dropped_events: u64,
    histogram: Arc<Mutex<DelayHistogram>>,
    /// Fills the histogram, and ends with the window.
    watching: Option<JoinHandle<()>>,
}

/// The probe of one process.
pub struct RoundTripProbe {
    clock: Arc<dyn MeasuringClock>,
    is_development: bool,
    /// `performance.timeOrigin`: the time of day at which `elapsed_ms` was 0.
    time_origin: f64,
    window: Mutex<Window>,
}

impl RoundTripProbe {
    /// `is_development` is `__KANGENTIC_DEV__`. Without it nothing is ever recorded.
    #[must_use]
    pub fn new(clock: Arc<dyn MeasuringClock>, is_development: bool) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "a time of day fits a double")]
        let time_origin = clock.now_ms() as f64 - clock.elapsed_ms();
        Self {
            clock,
            is_development,
            time_origin,
            window: Mutex::default(),
        }
    }

    /// `isRoundTripProbeArmed()`
    #[must_use]
    pub fn is_armed(&self) -> bool {
        self.is_development && self.clock.elapsed_ms() < lock(&self.window).armed_until
    }

    /// `armRoundTripProbe(durationMs)`: opens a window and forgets the last one. Call it inside the tokio
    /// runtime whose delay is to be measured.
    pub fn arm(&self, duration_ms: f64) -> ArmedWindow {
        if !self.is_development {
            return ArmedWindow {
                armed_at: Number::ZERO,
                armed_until: Number::ZERO,
            };
        }
        // Kept from the original: `NaN` stays one. No time is past the end of that window, so it records for
        // good, though it does not count as open.
        let bounded_ms = js::round(duration_ms).clamp(MIN_ARM_MS, MAX_ARM_MS);
        let histogram = Arc::new(Mutex::new(DelayHistogram::default()));
        // Ends its timer also when it is dropped before its first turn.
        let filling = AbortOnDrop(watch_delay(Arc::clone(&histogram), Arc::clone(&self.clock)));
        // A timer of Node that is given `NaN` waits a millisecond.
        let open_for =
            Duration::try_from_secs_f64(bounded_ms / 1_000.0).unwrap_or(Duration::from_millis(1));
        // The histogram ends with the window, so a late read still describes it.
        let watching = tokio::spawn(async move {
            tokio::time::sleep(open_for).await;
            drop(filling);
        });
        let mut window = lock(&self.window);
        if let Some(before) = window.watching.take() {
            before.abort();
        }
        let armed_at = self.clock.elapsed_ms();
        *window = Window {
            armed_at: Some(armed_at),
            armed_until: armed_at + bounded_ms,
            histogram,
            watching: Some(watching),
            ..Window::default()
        };
        ArmedWindow {
            armed_at: Number::new(armed_at),
            armed_until: Number::new(window.armed_until),
        }
    }

    /// `noteRoundTripStage(sessionId, stage, data)`. Only the length of `data` is kept.
    pub fn note_stage(&self, session_id: &str, stage: HostRoundTripStage, data: &str) {
        if !self.is_development {
            return;
        }
        let mut window = lock(&self.window);
        let at = self.clock.elapsed_ms();
        if at >= window.armed_until {
            return;
        }
        if window.events.len() >= EVENT_RING_SIZE {
            window.dropped_events += 1;
            return;
        }
        let is_write = stage == HostRoundTripStage::Write;
        let is_mouse = is_write && is_single_mouse_report(data);
        let is_key = is_write && !is_mouse && is_single_keystroke(data);
        window.events.push(HostRoundTripEvent {
            at: Number::new(at),
            session_id: session_id.to_owned(),
            stage,
            chars: js::length(data),
            mouse: is_mouse.then_some(true),
            key: is_key.then_some(true),
        });
    }

    /// `noteFlushTimer(sessionId, requestedMs, armedAtMs)`. `armed_at_ms` is the clock's `elapsed_ms` when
    /// the timer was set.
    pub fn note_flush_timer(&self, session_id: &str, requested_ms: f64, armed_at_ms: f64) {
        if !self.is_development {
            return;
        }
        let mut window = lock(&self.window);
        let at = self.clock.elapsed_ms();
        if at >= window.armed_until || window.flush_timers.len() >= FLUSH_TIMER_RING_SIZE {
            return;
        }
        window.flush_timers.push(FlushTimerSample {
            at: Number::new(at),
            session_id: session_id.to_owned(),
            requested_ms: Number::new(requested_ms),
            actual_ms: Number::new(js::round((at - armed_at_ms) * 100.0) / 100.0),
        });
    }

    /// `readRoundTripProbe()`
    #[must_use]
    pub fn read(&self) -> HostRoundTripReading {
        let window = lock(&self.window);
        let now = self.clock.elapsed_ms();
        let delay = lock(&window.histogram).summary();
        HostRoundTripReading {
            armed_at: window.armed_at.map(Number::new),
            armed_until: Number::new(window.armed_until),
            now: Number::new(now),
            time_origin: Some(Number::new(self.time_origin)),
            events: window.events.clone(),
            flush_timers: window.flush_timers.clone(),
            event_loop_delay: delay.map(|delay| EventLoopDelaySummary {
                samples: delay.count,
                mean_ms: rounded_tenth(delay.mean),
                p50_ms: rounded_tenth(delay.p50),
                p99_ms: rounded_tenth(delay.p99),
                max_ms: rounded_tenth(delay.max),
            }),
            dropped_events: window.dropped_events,
        }
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
