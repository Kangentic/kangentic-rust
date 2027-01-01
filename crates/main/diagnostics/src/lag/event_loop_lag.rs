//! How long the app's loop stood still, and which piece of work held it.
//!
//! [`LagMonitor::start`] watches the tokio runtime it is called in, so call it on the runtime of the thread
//! whose stalls matter. A timer every 100 ms sees how late it is, which says when a stall was. Work that is
//! known to block runs inside [`time_sync_work`], which says what it was. Join the two by the time of day.
//!
//! One process has one monitor, [`LagMonitor::global`], and the free functions use it. Only a development
//! build starts it. While it does not run, timed work costs one look at an atomic. A crate that must not
//! depend on this one opens a trace span with the label as its name, which [`crate::lag::span_layer`] times the
//! same way.
//!
//! The original also counts the pauses of the garbage collector as `gc:<kind>`. Rust has none.

use std::collections::VecDeque;
use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::utility_process::event_loop_watchdog::{SpanLabelSink, SpanLabels};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::ser::SerializeMap as _;
use serde::{Deserialize, Serialize, Serializer};
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval_at};

use crate::clock::{MeasuringClock, SystemMeasuringClock, iso_string};
use crate::lag::delay_histogram::{DelayHistogram, watch_delay};
use crate::lock;

/// The longest delay an idle app shows on Windows, whose timers tick about 15.6 ms apart.
pub const DELAY_FLOOR_MS: f64 = 18.4;
/// A delay window over this held a real block.
pub const DELAY_BACKSTOP_MS: f64 = 25.0;
/// A stall a person can notice.
pub const SPIKE_THRESHOLD_MS: f64 = 75.0;
/// How often the delay histogram asks to be woken.
pub const DELAY_RESOLUTION_MS: f64 = 1.0;

const SAMPLE_INTERVAL_MS: u32 = 100;
const RING_SIZE: usize = 120;
/// One frame at 60 Hz.
const SLOW_SYNC_THRESHOLD_MS: f64 = 16.0;
const SLOW_SYNC_RING_SIZE: usize = 200;
const LONG_SYNC_THRESHOLD_MS: f64 = 100.0;
const LONG_SYNC_RING_SIZE: usize = 100;
/// The start of a program holds the terminals' spawn thread alone, so it stays out of the long ring. It
/// would fill that ring within an hour.
const SPAWN_WORKER_LABEL_SEGMENT: &str = "spawn-worker:";
const DURATION_EDGES_MS: [u16; 7] = [4, 8, 16, 32, 64, 128, 256];
const DELAY_WINDOW_MS: u32 = 10_000;
const DELAY_WINDOW_RING_SIZE: usize = 1080;

/// One stall the 100 ms timer saw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLoopLagSpike {
    pub at: String,
    pub lag_ms: Number,
}

/// One piece of timed work that took a frame or longer. `at` is when it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlowSyncWork {
    pub at: String,
    pub label: String,
    pub ms: Number,
}

/// Ten seconds of the delay histogram. `at` is when they ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayWindow {
    pub at: String,
    pub max_ms: Number,
    pub p99_ms: Number,
    pub mean_ms: Number,
    /// What a tool wrote on the window, such as that a stall profile was saved in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How many reached 4, 8, 16, 32, 64, 128 and 256 ms. An object with those keys in JSON.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeCounts([u64; DURATION_EDGES_MS.len()]);

impl EdgeCounts {
    fn count(&mut self, value_ms: f64) {
        let reached = DURATION_EDGES_MS
            .iter()
            .take_while(|edge| value_ms >= f64::from(**edge));
        for (count, _) in self.0.iter_mut().zip(reached) {
            *count += 1;
        }
    }
}

impl Serialize for EdgeCounts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut members = serializer.serialize_map(Some(self.0.len()))?;
        for (edge, count) in DURATION_EDGES_MS.iter().zip(self.0) {
            members.serialize_entry(&edge.to_string(), &count)?;
        }
        members.end()
    }
}

/// Everything one label has timed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncWorkStats {
    pub count: u64,
    pub total_ms: Number,
    pub max_ms: Number,
    pub at_least_ms: EdgeCounts,
}

/// What the monitor has seen since it started. The counts only grow, so two reports subtract.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLoopLagReport {
    pub monitoring: bool,
    pub monitoring_for_ms: Option<i64>,
    pub sample_interval_ms: u32,
    pub spike_threshold_ms: Number,
    pub samples: u64,
    pub max_lag_ms: Number,
    pub spike_count: u64,
    pub recent_spikes: Vec<EventLoopLagSpike>,
    pub slow_sync_threshold_ms: Number,
    pub recent_slow_sync_work: Vec<SlowSyncWork>,
    /// Spans other processes sent. They never held this loop.
    pub recent_relayed_slow_sync_work: Vec<SlowSyncWork>,
    pub long_sync_threshold_ms: Number,
    pub recent_long_sync_work: Vec<SlowSyncWork>,
    pub sync_work_by_label: IndexMap<String, SyncWorkStats>,
    pub lag_at_least_ms: EdgeCounts,
    pub delay_resolution_ms: Number,
    pub delay_window_ms: u32,
    pub delay_floor_ms: Number,
    pub delay_backstop_ms: Number,
    pub recent_delay_windows: Vec<DelayWindow>,
    pub delay_window_max_at_least_ms: EdgeCounts,
}

/// One thing the monitor kept, as its listener gets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LagRecord {
    Spike(EventLoopLagSpike),
    Span(LagSpan),
    Window(DelayWindow),
}

/// A slow span, and whether another process measured it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LagSpan {
    pub relayed: bool,
    #[serde(flatten)]
    pub work: SlowSyncWork,
}

impl LagRecord {
    /// Whether another process has to hear of it at once: a stall, or a window that held one. A span
    /// travels by itself.
    #[must_use]
    pub fn is_block(&self) -> bool {
        match self {
            Self::Spike(_) => true,
            Self::Span(_) => false,
            Self::Window(window) => window.max_ms >= DELAY_BACKSTOP_MS,
        }
    }
}

/// Told of each record, and which process sent it when it is not this one's. After an error it is not told
/// of anything again.
pub type LagRecordSink =
    Arc<dyn Fn(&LagRecord, Option<&str>) -> Result<(), Box<dyn Error + Send + Sync>> + Send + Sync>;

/// Told the label and the length of each slow span.
pub type SpanRelay = Arc<dyn Fn(&str, f64) + Send + Sync>;

#[derive(Default)]
struct Label {
    count: u64,
    total_ms: f64,
    max_ms: f64,
    at_least_ms: EdgeCounts,
}

#[derive(Default)]
struct Seen {
    started_at_ms: Option<i64>,
    last_fire: f64,
    samples: u64,
    max_lag_ms: f64,
    spike_count: u64,
    recent_spikes: VecDeque<EventLoopLagSpike>,
    recent_slow: VecDeque<SlowSyncWork>,
    recent_relayed: VecDeque<SlowSyncWork>,
    recent_long: VecDeque<SlowSyncWork>,
    by_label: IndexMap<String, Label>,
    lag_at_least_ms: EdgeCounts,
    window_note: Option<String>,
    recent_windows: VecDeque<DelayWindow>,
    window_max_at_least_ms: EdgeCounts,
}

impl Seen {
    fn sync_work_by_label(&self) -> IndexMap<String, SyncWorkStats> {
        let stats = |(label, stats): (&String, &Label)| {
            let stats = SyncWorkStats {
                count: stats.count,
                total_ms: rounded(stats.total_ms),
                max_ms: rounded(stats.max_ms),
                at_least_ms: stats.at_least_ms,
            };
            (label.clone(), stats)
        };
        self.by_label.iter().map(stats).collect()
    }
}

struct Timers {
    tasks: [JoinHandle<()>; 3],
    histogram: Arc<Mutex<DelayHistogram>>,
}

/// The labels of the work now running, the newest last. The original has one thread, so its newest is
/// always the innermost. Here two threads can time work at once, and the end of one leaves the other's.
#[derive(Default)]
struct RunningLabels {
    next: u64,
    running: Vec<(u64, String)>,
}

/// Work that [`LagMonitor::begin`] saw start.
#[derive(Default)]
pub(crate) struct RunningSpan {
    started: Option<f64>,
    announced: Option<u64>,
}

/// The monitor of one process. See the module.
pub struct LagMonitor {
    clock: Arc<dyn MeasuringClock>,
    seen: Mutex<Seen>,
    timers: Mutex<Option<Timers>>,
    record_sink: Mutex<Option<LagRecordSink>>,
    span_relay: Mutex<Option<SpanRelay>>,
    label_sink: Mutex<Option<SpanLabelSink>>,
    labels: Mutex<RunningLabels>,
    /// Held while a label is worked out and told, so the last one told is the one that holds.
    announcing: Mutex<()>,
    /// Whether `timers`, `span_relay` and `label_sink` hold something, for the work that is timed.
    is_monitoring: AtomicBool,
    is_relaying: AtomicBool,
    is_announcing: AtomicBool,
}

static GLOBAL: LazyLock<Arc<LagMonitor>> =
    LazyLock::new(|| Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default()))));

fn push_bounded<T>(ring: &mut VecDeque<T>, item: T, size: usize) {
    ring.push_back(item);
    while ring.len() > size {
        ring.pop_front();
    }
}

fn rounded(value: f64) -> Number {
    Number::new(js::round(value))
}

pub(crate) fn rounded_tenth(value: f64) -> Number {
    Number::new(js::round(value * 10.0) / 10.0)
}

fn all<T: Clone>(ring: &VecDeque<T>) -> Vec<T> {
    ring.iter().cloned().collect()
}

impl LagMonitor {
    #[must_use]
    pub fn new(clock: Arc<dyn MeasuringClock>) -> Self {
        Self {
            clock,
            seen: Mutex::default(),
            timers: Mutex::default(),
            record_sink: Mutex::default(),
            span_relay: Mutex::default(),
            label_sink: Mutex::default(),
            labels: Mutex::default(),
            announcing: Mutex::default(),
            is_monitoring: AtomicBool::new(false),
            is_relaying: AtomicBool::new(false),
            is_announcing: AtomicBool::new(false),
        }
    }

    /// The monitor of this process.
    #[must_use]
    pub fn global() -> &'static Arc<Self> {
        &GLOBAL
    }

    /// `startEventLoopLagMonitor()`. Call it inside a tokio runtime, which is the one it watches. A second
    /// call does nothing.
    pub fn start(self: &Arc<Self>) {
        let mut timers = lock(&self.timers);
        if timers.is_some() {
            return;
        }
        {
            let mut seen = lock(&self.seen);
            seen.started_at_ms = Some(self.clock.now_ms());
            seen.last_fire = self.clock.elapsed_ms();
        }
        let histogram = Arc::new(Mutex::new(DelayHistogram::default()));
        *timers = Some(Timers {
            tasks: [
                self.every(SAMPLE_INTERVAL_MS, Self::sample),
                self.every(DELAY_WINDOW_MS, Self::close_delay_window),
                watch_delay(Arc::clone(&histogram), Arc::clone(&self.clock)),
            ],
            histogram,
        });
        self.is_monitoring.store(true, Ordering::Relaxed);
    }

    fn every(self: &Arc<Self>, milliseconds: u32, run: fn(&Self)) -> JoinHandle<()> {
        let monitor = Arc::clone(self);
        let period = Duration::from_millis(milliseconds.into());
        tokio::spawn(async move {
            let mut timer = interval_at(tokio::time::Instant::now() + period, period);
            // A late turn starts the next wait, as a timer of Node does.
            timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                timer.tick().await;
                run(&monitor);
            }
        })
    }

    /// `stopEventLoopLagMonitor()`. What was counted stays.
    pub fn stop(&self) {
        if let Some(timers) = lock(&self.timers).take() {
            for task in timers.tasks {
                task.abort();
            }
        }
        self.is_monitoring.store(false, Ordering::Relaxed);
    }

    fn sample(&self) {
        let now = self.clock.elapsed_ms();
        let spike = {
            let mut seen = lock(&self.seen);
            let lag = now - seen.last_fire - f64::from(SAMPLE_INTERVAL_MS);
            seen.last_fire = now;
            seen.samples += 1;
            seen.max_lag_ms = seen.max_lag_ms.max(lag);
            seen.lag_at_least_ms.count(lag);
            if lag < SPIKE_THRESHOLD_MS {
                return;
            }
            seen.spike_count += 1;
            let spike = EventLoopLagSpike {
                at: iso_string(self.clock.now_ms()),
                lag_ms: rounded(lag),
            };
            push_bounded(&mut seen.recent_spikes, spike.clone(), RING_SIZE);
            spike
        };
        self.emit(&LagRecord::Spike(spike), None);
    }

    /// `markCurrentDelayWindow(note)`: writes `note` on the window that closes next.
    pub fn mark_current_delay_window(&self, note: &str) {
        lock(&self.seen).window_note = Some(note.to_owned());
    }

    /// `closeDelayWindow()`: ends the window now. Nothing is recorded until the histogram's timer has woken
    /// once more, so a block that follows at once is in no window.
    pub fn close_delay_window(&self) {
        let summary = {
            let timers = lock(&self.timers);
            let Some(timers) = &*timers else { return };
            let mut histogram = lock(&timers.histogram);
            let summary = histogram.summary();
            histogram.reset();
            summary
        };
        let window = {
            let mut seen = lock(&self.seen);
            let note = seen.window_note.take();
            let Some(summary) = summary else { return };
            let window = DelayWindow {
                at: iso_string(self.clock.now_ms()),
                max_ms: rounded_tenth(summary.max),
                p99_ms: rounded_tenth(summary.p99),
                mean_ms: rounded_tenth(summary.mean),
                note: note.filter(|note| !note.is_empty()),
            };
            push_bounded(
                &mut seen.recent_windows,
                window.clone(),
                DELAY_WINDOW_RING_SIZE,
            );
            seen.window_max_at_least_ms.count(summary.max);
            window
        };
        self.emit(&LagRecord::Window(window), None);
    }

    /// `setLagRecordSink(sink)`: hands every stall, slow span and window on as it is kept. One at a time.
    pub fn set_record_sink(&self, sink: Option<LagRecordSink>) {
        *lock(&self.record_sink) = sink;
    }

    /// `relayLagRecord(relayedFrom, record)`: passes on what another process recorded.
    pub fn relay_record(&self, relayed_from: &str, record: &LagRecord) {
        self.emit(record, Some(relayed_from));
    }

    /// Runs with no lock held, because a listener may time work of its own.
    fn emit(&self, record: &LagRecord, relayed_from: Option<&str>) {
        let Some(sink) = lock(&self.record_sink).clone() else {
            return;
        };
        if let Err(error) = sink(record, relayed_from) {
            lock(&self.record_sink).take_if(|current| Arc::ptr_eq(current, &sink));
            tracing::warn!("[event-loop-lag] the record sink threw and was removed: {error}");
        }
    }

    fn count_span(&self, label: &str, elapsed_ms: f64, relayed: bool) {
        let work = {
            let mut seen = lock(&self.seen);
            if !seen.by_label.contains_key(label) {
                seen.by_label.insert(label.to_owned(), Label::default());
            }
            if let Some(stats) = seen.by_label.get_mut(label) {
                stats.count += 1;
                stats.total_ms += elapsed_ms;
                stats.max_ms = stats.max_ms.max(elapsed_ms);
                stats.at_least_ms.count(elapsed_ms);
            }
            if elapsed_ms < SLOW_SYNC_THRESHOLD_MS {
                return;
            }
            let work = SlowSyncWork {
                at: iso_string(self.clock.now_ms()),
                label: label.to_owned(),
                ms: rounded(elapsed_ms),
            };
            let ring = if relayed {
                &mut seen.recent_relayed
            } else {
                &mut seen.recent_slow
            };
            push_bounded(ring, work.clone(), SLOW_SYNC_RING_SIZE);
            if elapsed_ms >= LONG_SYNC_THRESHOLD_MS && !label.contains(SPAWN_WORKER_LABEL_SEGMENT) {
                push_bounded(&mut seen.recent_long, work.clone(), LONG_SYNC_RING_SIZE);
            }
            work
        };
        self.emit(&LagRecord::Span(LagSpan { relayed, work }), None);
    }

    /// `recordRelayedSyncSpan(label, elapsedMs)`: counts a slow span another process measured. The label
    /// says which, as in `pty-host:`.
    pub fn record_relayed_sync_span(&self, label: &str, elapsed_ms: f64) {
        if self.is_monitoring.load(Ordering::Relaxed) {
            self.count_span(label, elapsed_ms, true);
        }
    }

    /// `recordSyncSpan(label, elapsedMs)`: counts work its caller measured.
    pub fn record_sync_span(&self, label: &str, elapsed_ms: f64) {
        if elapsed_ms >= SLOW_SYNC_THRESHOLD_MS && self.is_relaying.load(Ordering::Relaxed) {
            let relay = lock(&self.span_relay).clone();
            if let Some(relay) = relay {
                relay(label, elapsed_ms);
            }
        }
        if self.is_timing_sync_work() {
            self.count_span(label, elapsed_ms, false);
        }
    }

    /// `relaySlowSyncSpans(relay)`: hands every slow span to `relay`, in a process that runs no monitor. The
    /// process counts its spans by label from then on.
    pub fn relay_slow_sync_spans(&self, relay: Option<SpanRelay>) {
        self.is_relaying.store(relay.is_some(), Ordering::Relaxed);
        *lock(&self.span_relay) = relay;
    }

    /// `isTimingSyncWork()`: whether spans are counted.
    #[must_use]
    pub fn is_timing_sync_work(&self) -> bool {
        self.is_monitoring.load(Ordering::Relaxed) || self.is_relaying.load(Ordering::Relaxed)
    }

    /// `timeSyncWork(label, work)`: runs `work`, and counts how long it took under `label`. Work that panics
    /// is counted too.
    pub fn time_sync_work<T>(&self, label: &str, work: impl FnOnce() -> T) -> T {
        struct Ending<'a>(&'a LagMonitor, &'a str, RunningSpan);
        impl Drop for Ending<'_> {
            fn drop(&mut self) {
                self.0.end(self.1, std::mem::take(&mut self.2));
            }
        }
        let _ending = Ending(self, label, self.begin(label));
        work()
    }

    pub(crate) fn begin(&self, label: &str) -> RunningSpan {
        let announced = self.is_announcing.load(Ordering::Relaxed).then(|| {
            let _announcing = lock(&self.announcing);
            let id = {
                let mut labels = lock(&self.labels);
                labels.next += 1;
                let id = labels.next;
                labels.running.push((id, label.to_owned()));
                id
            };
            self.announce(Some(label));
            id
        });
        let started = self.is_timing_sync_work().then(|| self.clock.elapsed_ms());
        RunningSpan { started, announced }
    }

    pub(crate) fn end(&self, label: &str, span: RunningSpan) {
        if let Some(started) = span.started {
            self.record_sync_span(label, self.clock.elapsed_ms() - started);
        }
        if let Some(ended) = span.announced {
            let _announcing = lock(&self.announcing);
            let left = {
                let mut labels = lock(&self.labels);
                labels.running.retain(|(id, _)| *id != ended);
                labels.running.last().map(|(_, label)| label.clone())
            };
            self.announce(left.as_deref());
        }
    }

    /// Call it with [`Self::announcing`] held. A listener must not time work, which would call it again.
    fn announce(&self, label: Option<&str>) {
        let sink = lock(&self.label_sink).clone();
        if let Some(sink) = sink {
            sink(label);
        }
    }

    /// `slowSyncWorkSince(sinceMs)`: this process's slow spans that ended at `since_ms` or later.
    #[must_use]
    pub fn slow_sync_work_since(&self, since_ms: i64) -> Vec<SlowSyncWork> {
        let since = iso_string(since_ms);
        let seen = lock(&self.seen);
        // Times in this form sort as text.
        let spans = seen.recent_slow.iter().filter(|span| span.at >= since);
        spans.cloned().collect()
    }

    /// `getSyncWorkByLabel()`
    #[must_use]
    pub fn sync_work_by_label(&self) -> IndexMap<String, SyncWorkStats> {
        lock(&self.seen).sync_work_by_label()
    }

    /// `getEventLoopLagReport()`
    #[must_use]
    pub fn report(&self) -> EventLoopLagReport {
        let now_ms = self.clock.now_ms();
        let seen = lock(&self.seen);
        EventLoopLagReport {
            monitoring: self.is_monitoring.load(Ordering::Relaxed),
            monitoring_for_ms: seen.started_at_ms.map(|started| now_ms - started),
            sample_interval_ms: SAMPLE_INTERVAL_MS,
            spike_threshold_ms: Number::new(SPIKE_THRESHOLD_MS),
            samples: seen.samples,
            max_lag_ms: rounded(seen.max_lag_ms),
            spike_count: seen.spike_count,
            recent_spikes: all(&seen.recent_spikes),
            slow_sync_threshold_ms: Number::new(SLOW_SYNC_THRESHOLD_MS),
            recent_slow_sync_work: all(&seen.recent_slow),
            recent_relayed_slow_sync_work: all(&seen.recent_relayed),
            long_sync_threshold_ms: Number::new(LONG_SYNC_THRESHOLD_MS),
            recent_long_sync_work: all(&seen.recent_long),
            sync_work_by_label: seen.sync_work_by_label(),
            lag_at_least_ms: seen.lag_at_least_ms,
            delay_resolution_ms: Number::new(DELAY_RESOLUTION_MS),
            delay_window_ms: DELAY_WINDOW_MS,
            delay_floor_ms: Number::new(DELAY_FLOOR_MS),
            delay_backstop_ms: Number::new(DELAY_BACKSTOP_MS),
            recent_delay_windows: all(&seen.recent_windows),
            delay_window_max_at_least_ms: seen.window_max_at_least_ms,
        }
    }
}

impl SpanLabels for LagMonitor {
    fn set_sync_span_label_sink(&self, sink: Option<SpanLabelSink>) {
        self.is_announcing.store(sink.is_some(), Ordering::Relaxed);
        lock(&self.labels).running.clear();
        *lock(&self.label_sink) = sink;
    }
}

/// [`LagMonitor::time_sync_work`] on the monitor of this process.
pub fn time_sync_work<T>(label: &str, work: impl FnOnce() -> T) -> T {
    GLOBAL.time_sync_work(label, work)
}

/// [`LagMonitor::record_sync_span`] on the monitor of this process.
pub fn record_sync_span(label: &str, elapsed_ms: f64) {
    GLOBAL.record_sync_span(label, elapsed_ms);
}

/// [`LagMonitor::is_timing_sync_work`] on the monitor of this process.
#[must_use]
pub fn is_timing_sync_work() -> bool {
    GLOBAL.is_timing_sync_work()
}
