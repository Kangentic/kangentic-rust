//! The lag monitor and the round trip probe, on clocks the test moves by hand.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::utility_process::event_loop_watchdog::SpanLabels as _;
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::{LagMonitor, LagRecord};
use kangentic_diagnostics::lag::round_trip_probe::{HostRoundTripStage, RoundTripProbe};
use kangentic_diagnostics::lag::span_layer::SpanTimingLayer;
use serde::Deserialize;
use serde_json::{Value, json};
use tracing_subscriber::layer::SubscriberExt as _;

use crate::load;

/// 2026-11-24T04:00:00.000Z
pub const START_MS: i64 = 1_795_492_800_000;

pub struct HandClock {
    now_ms: Mutex<i64>,
    elapsed_ms: Mutex<f64>,
}

impl HandClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            now_ms: Mutex::new(START_MS),
            elapsed_ms: Mutex::new(1000.0),
        })
    }

    pub fn set_now(&self, now_ms: i64) {
        *self.now_ms.lock().unwrap() = now_ms;
    }

    fn forward(&self, milliseconds: f64) {
        *self.elapsed_ms.lock().unwrap() += milliseconds;
    }
}

impl MeasuringClock for HandClock {
    fn now_ms(&self) -> i64 {
        *self.now_ms.lock().unwrap()
    }

    fn elapsed_ms(&self) -> f64 {
        *self.elapsed_ms.lock().unwrap()
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Start,
    Stop,
    RelayOn,
    RelayOff,
    LabelsOn,
    LabelsOff,
    SinkOn,
    SinkOff,
    Turn {
        late_ms: f64,
        times: Option<u32>,
    },
    Own {
        label: String,
        ms: f64,
        times: Option<u32>,
    },
    Relayed {
        label: String,
        ms: f64,
        times: Option<u32>,
    },
    Work {
        label: String,
        ms: f64,
        times: Option<u32>,
    },
    Nested {
        labels: Vec<String>,
        ms: f64,
    },
    Since {
        ago_ms: i64,
    },
    RelayRecord {
        from: String,
        record: LagRecord,
    },
    Report,
}

fn nest(monitor: &LagMonitor, clock: &HandClock, labels: &[String], ms: f64) {
    if let Some((label, inner)) = labels.split_first() {
        monitor.time_sync_work(label, || {
            clock.forward(ms);
            nest(monitor, clock, inner, ms);
        });
    }
}

fn labels(label: &str, times: Option<u32>) -> impl Iterator<Item = String> {
    (0..times.unwrap_or(1)).map(move |index| label.replace('#', &index.to_string()))
}

#[tokio::test(start_paused = true)]
async fn counts_stalls_and_timed_work_as_the_original_does() {
    for case in load("lag-monitor") {
        let clock = HandClock::new();
        let monitor = Arc::new(LagMonitor::new(clock.clone()));
        let happened = Arc::new(Mutex::new(Vec::<Value>::new()));
        let note = |value: Value| happened.lock().unwrap().push(value);
        for step in case.argument::<Vec<Step>>(0) {
            match step {
                Step::Start if monitor.report().monitoring => monitor.start(),
                Step::Start => {
                    monitor.start();
                    // Past the next turn of the timers, so each turn below falls between two of these waits.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Step::Stop => monitor.stop(),
                Step::RelayOn => monitor.relay_slow_sync_spans(Some(Arc::new({
                    let happened = Arc::clone(&happened);
                    move |label, ms| {
                        happened
                            .lock()
                            .unwrap()
                            .push(json!({ "relay": label, "ms": ms }))
                    }
                }))),
                Step::RelayOff => monitor.relay_slow_sync_spans(None),
                Step::LabelsOn => monitor.set_sync_span_label_sink(Some(Arc::new({
                    let happened = Arc::clone(&happened);
                    move |label| happened.lock().unwrap().push(json!({ "label": label }))
                }))),
                Step::LabelsOff => monitor.set_sync_span_label_sink(None),
                Step::SinkOn => monitor.set_record_sink(Some(Arc::new({
                    let happened = Arc::clone(&happened);
                    move |record, from| {
                        let told =
                            json!({ "record": record, "from": from, "block": record.is_block() });
                        happened.lock().unwrap().push(told);
                        Ok(())
                    }
                }))),
                Step::SinkOff => monitor.set_record_sink(None),
                Step::Turn { late_ms, times } => {
                    for _ in 0..times.unwrap_or(1) {
                        clock.forward(100.0 + late_ms);
                        *clock.now_ms.lock().unwrap() += 100;
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
                Step::Own { label, ms, times } => {
                    labels(&label, times).for_each(|label| monitor.record_sync_span(&label, ms));
                }
                Step::Relayed { label, ms, times } => {
                    labels(&label, times)
                        .for_each(|label| monitor.record_relayed_sync_span(&label, ms));
                }
                Step::Work { label, ms, times } => {
                    labels(&label, times)
                        .for_each(|label| monitor.time_sync_work(&label, || clock.forward(ms)));
                }
                Step::Nested { labels, ms } => nest(&monitor, &clock, &labels, ms),
                Step::Since { ago_ms } => {
                    note(json!({ "since": monitor.slow_sync_work_since(clock.now_ms() - ago_ms) }));
                }
                Step::RelayRecord { from, record } => monitor.relay_record(&from, &record),
                Step::Report => {
                    let mut report = json!(monitor.report());
                    // The original's histogram never woke, because its script ran in one turn of the loop.
                    report["recentDelayWindows"] = json!([]);
                    for count in report["delayWindowMaxAtLeastMs"]
                        .as_object_mut()
                        .unwrap()
                        .values_mut()
                    {
                        *count = json!(0);
                    }
                    note(json!({ "report": report }));
                }
            }
        }
        case.assert_returns(&*happened.lock().unwrap());
    }
}

#[tokio::test(start_paused = true)]
async fn closes_a_window_with_its_note_and_the_next_has_none() {
    let clock = HandClock::new();
    let monitor = Arc::new(LagMonitor::new(clock.clone()));
    let windows = Arc::new(Mutex::new(Vec::new()));
    monitor.set_record_sink(Some(Arc::new({
        let windows = Arc::clone(&windows);
        move |record, _| {
            windows.lock().unwrap().push(json!(record));
            Ok(())
        }
    })));
    monitor.start();
    // Each turn of the 1 ms timer finds the clock moved by this much.
    let turns = async |waits: &[f64]| {
        for wait in waits {
            tokio::time::sleep(Duration::from_millis(1)).await;
            clock.forward(*wait);
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    };
    turns(&[30.0, 10.0, 5.0]).await;
    monitor.mark_current_delay_window("stall-profiler");
    monitor.close_delay_window();
    // Nothing since the reset, so there is no window, and its note is gone.
    monitor.mark_current_delay_window("lost");
    monitor.close_delay_window();
    turns(&[1.0, 1.0, 40.26]).await;
    monitor.close_delay_window();
    let report = json!(monitor.report());
    monitor.stop();
    let window = |max: Value, mean: Value| json!({ "at": "2026-11-24T04:00:00.000Z", "maxMs": max, "p99Ms": max, "meanMs": mean });
    let mut expected = [
        window(json!(30), json!(15)),
        window(json!(40.3), json!(14.1)),
    ];
    expected[0]["note"] = json!("stall-profiler");
    assert_eq!(report["recentDelayWindows"], json!(expected));
    assert_eq!(report["delayWindowMaxAtLeastMs"]["16"], 2);
    assert_eq!(report["delayWindowMaxAtLeastMs"]["32"], 1);
    for window in &mut expected {
        window["kind"] = json!("window");
    }
    assert_eq!(json!(*windows.lock().unwrap()), json!(expected));
}

#[tokio::test(start_paused = true)]
async fn a_window_closes_by_itself_every_ten_seconds() {
    let clock = HandClock::new();
    let monitor = Arc::new(LagMonitor::new(clock.clone()));
    monitor.start();
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(5_100)).await;
        clock.forward(5_100.0);
    }
    assert_eq!(monitor.report().recent_delay_windows.len(), 2);
    monitor.stop();
}

#[tokio::test(start_paused = true)]
async fn a_window_has_the_99th_percentile_and_only_the_newest_windows_stay() {
    let clock = HandClock::new();
    let monitor = Arc::new(LagMonitor::new(clock.clone()));
    monitor.start();
    let turns = async |waits: &[f64]| {
        for wait in waits {
            tokio::time::sleep(Duration::from_millis(1)).await;
            clock.forward(*wait);
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
        monitor.close_delay_window();
    };
    // Rounded it is 16, and the count goes by what it was.
    turns(&[15.96]).await;
    let report = json!(monitor.report());
    assert_eq!(report["recentDelayWindows"][0]["maxMs"], 16);
    assert_eq!(report["delayWindowMaxAtLeastMs"]["16"], 0);

    let mut waits = vec![1.0; 197];
    waits.extend([5.0, 30.0, 31.0]);
    turns(&waits).await;
    let window = &json!(monitor.report())["recentDelayWindows"][1];
    assert_eq!(
        (&window["maxMs"], &window["p99Ms"]),
        (&json!(31), &json!(5))
    );

    for _ in 0..1_080 {
        turns(&[2.0]).await;
    }
    let kept = monitor.report().recent_delay_windows;
    assert_eq!(kept.len(), 1_080);
    assert!(kept.iter().all(|window| window.max_ms == 2.0));
    monitor.stop();
}

#[test]
fn a_listener_that_fails_is_dropped_and_the_span_is_kept() {
    let monitor = LagMonitor::new(HandClock::new());
    let calls = Arc::new(Mutex::new(0));
    monitor.set_record_sink(Some(Arc::new({
        let calls = Arc::clone(&calls);
        move |_, _| {
            *calls.lock().unwrap() += 1;
            Err("disk gone".into())
        }
    })));
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| {})));
    monitor.record_sync_span("db:transaction", 40.0);
    monitor.record_sync_span("db:transaction", 50.0);
    assert_eq!(*calls.lock().unwrap(), 1);
    let kept = monitor.report().recent_slow_sync_work;
    assert_eq!(
        kept.iter().map(|span| span.ms.get()).collect::<Vec<_>>(),
        [40.0, 50.0]
    );
}

#[test]
fn work_that_panics_is_counted_and_the_panic_goes_on() {
    let clock = HandClock::new();
    let monitor = LagMonitor::new(clock.clone());
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| {})));
    let work = std::panic::AssertUnwindSafe(|| {
        monitor.time_sync_work("throwing", || {
            clock.forward(80.0);
            panic!("boom")
        })
    });
    let result: Result<(), _> = std::panic::catch_unwind(work);
    assert!(result.is_err());
    assert_eq!(monitor.sync_work_by_label()["throwing"].max_ms, 80.0);
}

#[test]
fn a_trace_span_of_the_app_is_timed_like_work() {
    let clock = HandClock::new();
    let monitor = Arc::new(LagMonitor::new(clock.clone()));
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| {})));
    let heard = Arc::new(Mutex::new(Vec::new()));
    monitor.set_sync_span_label_sink(Some(Arc::new({
        let heard = Arc::clone(&heard);
        move |label| heard.lock().unwrap().push(label.map(str::to_owned))
    })));
    let subscriber = tracing_subscriber::registry().with(SpanTimingLayer::new(monitor.clone()));
    kangentic_port_fixtures::keep_every_line();
    tracing::subscriber::with_default(subscriber, || {
        let outer = tracing::trace_span!(target: "kangentic_pty_output::buffer", "pty:flush");
        outer.in_scope(|| {
            clock.forward(20.0);
            tracing::trace_span!(target: "hyper::client", "request")
                .in_scope(|| clock.forward(1.0));
            tracing::info_span!(target: "kangentic_app", "not-timed")
                .in_scope(|| clock.forward(1.0));
            tracing::trace_span!(target: "kangentic_app", "db:read")
                .in_scope(|| clock.forward(5.0));
        });
        // A span that is entered again is timed again.
        outer.in_scope(|| clock.forward(4.0));
    });
    let counted = monitor.sync_work_by_label();
    let counted: Vec<_> = counted
        .iter()
        .map(|(label, stats)| (label.as_str(), stats.count, stats.total_ms.get()))
        .collect();
    assert_eq!(counted, [("db:read", 1, 5.0), ("pty:flush", 2, 31.0)]);
    let some = |label: &str| Some(label.to_owned());
    let expected = [
        some("pty:flush"),
        some("db:read"),
        some("pty:flush"),
        None,
        some("pty:flush"),
        None,
    ];
    assert_eq!(*heard.lock().unwrap(), expected);
}

#[tokio::test(start_paused = true)]
async fn a_probe_window_keeps_what_happens_in_it() {
    let clock = HandClock::new();
    let probe = RoundTripProbe::new(clock.clone(), true);
    probe.note_stage("early", HostRoundTripStage::Data, "x");
    assert!(!probe.is_armed());
    assert_eq!(json!(probe.read())["armedAt"], Value::Null);
    let window = probe.arm(10.0);
    assert_eq!(
        json!(window),
        json!({ "armedAt": 1000, "armedUntil": 1100 })
    );
    assert!(probe.is_armed());
    probe.note_stage("one", HostRoundTripStage::Write, "\x1b[<64;10;5M");
    probe.note_stage("one", HostRoundTripStage::Write, "a");
    probe.note_stage("one", HostRoundTripStage::Write, "ls\r");
    probe.note_stage("one", HostRoundTripStage::Data, "a");
    tokio::time::sleep(Duration::from_millis(1)).await;
    clock.forward(18.126);
    tokio::time::sleep(Duration::from_millis(1)).await;
    probe.note_stage("one", HostRoundTripStage::Flush, "\u{1f600}");
    probe.note_flush_timer("one", 16.0, 1000.0);
    let reading = json!(probe.read());
    assert_eq!(
        reading,
        json!({
            "armedAt": 1000,
            "armedUntil": 1100,
            "now": 1018.126,
            "timeOrigin": START_MS - 1000,
            "events": [
                { "at": 1000, "sessionId": "one", "stage": "write", "chars": 11, "mouse": true },
                { "at": 1000, "sessionId": "one", "stage": "write", "chars": 1, "key": true },
                { "at": 1000, "sessionId": "one", "stage": "write", "chars": 3 },
                { "at": 1000, "sessionId": "one", "stage": "data", "chars": 1 },
                { "at": 1018.126, "sessionId": "one", "stage": "flush", "chars": 2 },
            ],
            "flushTimers": [{ "at": 1018.126, "sessionId": "one", "requestedMs": 16, "actualMs": 18.13 }],
            "eventLoopDelay": { "samples": 1, "meanMs": 18.1, "p50Ms": 18.1, "p99Ms": 18.1, "maxMs": 18.1 },
            "droppedEvents": 0,
        })
    );
    // The window ends, and its histogram with it.
    tokio::time::sleep(Duration::from_millis(150)).await;
    clock.forward(81.874);
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert!(!probe.is_armed());
    probe.note_stage("late", HostRoundTripStage::Data, "x");
    probe.note_flush_timer("late", 16.0, 1000.0);
    let late = json!(probe.read());
    assert_eq!(late["events"], reading["events"]);
    assert_eq!(late["flushTimers"], reading["flushTimers"]);
    assert_eq!(late["eventLoopDelay"], reading["eventLoopDelay"]);
    let window = probe.arm(1e9);
    assert_eq!(window.armed_until.get() - window.armed_at.get(), 120_000.0);
    assert!(probe.read().events.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_probe_drops_what_is_past_its_cap_and_a_release_build_records_nothing() {
    let probe = RoundTripProbe::new(HandClock::new(), true);
    probe.arm(1_000.0);
    for _ in 0..50_002 {
        probe.note_stage("one", HostRoundTripStage::Data, "x");
    }
    for _ in 0..20_001 {
        probe.note_flush_timer("one", 16.0, 1000.0);
    }
    let reading = probe.read();
    assert_eq!((reading.events.len(), reading.dropped_events), (50_000, 2));
    assert_eq!(reading.flush_timers.len(), 20_000);

    let release = RoundTripProbe::new(HandClock::new(), false);
    let window = release.arm(1_000.0);
    assert_eq!(
        (window.armed_at.get(), window.armed_until.get()),
        (0.0, 0.0)
    );
    release.note_stage("one", HostRoundTripStage::Data, "x");
    release.note_flush_timer("one", 16.0, 0.0);
    assert!(!release.is_armed());
    let reading = release.read();
    assert!(
        reading.events.is_empty() && reading.flush_timers.is_empty() && reading.armed_at.is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn a_probe_armed_again_leaves_no_timer_behind() {
    let clock = HandClock::new();
    let probe = RoundTripProbe::new(clock.clone(), true);
    probe.arm(1_000.0);
    probe.note_stage("before", HostRoundTripStage::Data, "x");
    probe.arm(100.0);
    assert!(probe.read().events.is_empty());
    tokio::time::sleep(Duration::from_millis(1)).await;
    clock.forward(7.0);
    tokio::time::sleep(Duration::from_millis(1)).await;
    let delay = probe.read().event_loop_delay.unwrap();
    assert_eq!((delay.samples, delay.max_ms.get()), (1, 7.0));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let runtime = tokio::runtime::Handle::current();
    assert_eq!(runtime.metrics().num_alive_tasks(), 0);

    // A window that is no number is not open, and records all the same.
    assert!(probe.arm(f64::NAN).armed_until.get().is_nan());
    probe.note_stage("one", HostRoundTripStage::Data, "x");
    assert!(!probe.is_armed());
    assert_eq!(probe.read().events.len(), 1);
}

/// The parts that have no monitor of their own count on the one of the process.
#[test]
fn work_of_a_part_reaches_the_monitor_of_the_process() {
    use kangentic_diagnostics::lag::event_loop_lag::{is_timing_sync_work, record_sync_span};

    let heard = Arc::new(Mutex::new(Vec::new()));
    LagMonitor::global().relay_slow_sync_spans(Some(Arc::new({
        let heard = Arc::clone(&heard);
        move |label, _| heard.lock().unwrap().push(label.to_owned())
    })));
    assert!(is_timing_sync_work());
    record_sync_span("global:probe", 200.0);
    LagMonitor::global().relay_slow_sync_spans(None);
    assert!(
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|label| label == "global:probe")
    );

    // Stopping what never started is nothing.
    let monitor = LagMonitor::new(HandClock::new());
    monitor.stop();
    assert!(!monitor.report().monitoring);
}
