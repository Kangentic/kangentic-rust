//! `event-loop-watchdog.ts`: a thread that writes a line when a worker's loop stops turning, and names the
//! step that holds it. The line lands in the worker's stderr, which is read once the worker is given up on.

use std::io::Write as _;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::lock;
use crate::utility_process::stderr_tail::{EVENT_LOOP_HELD_PHRASE, PROCESS_NOT_SCHEDULED_PHRASE};

/// How many bytes of a step's name are written.
pub const LABEL_BYTES: usize = 96;
/// How often the loop shows that it turns.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(500);
/// How often the thread looks.
pub const WATCHDOG_CHECK_INTERVAL: Duration = Duration::from_millis(1_000);
/// How many looks in a row without a turn count as a held loop.
pub const WATCHDOG_HELD_CHECKS: u32 = 5;
/// A look this late says that the process itself did not run.
pub const WATCHDOG_NOT_SCHEDULED: Duration = Duration::from_millis(3_000);

/// Told the label of the step that starts, and what is left when it ends.
pub type SpanLabelSink = Arc<dyn Fn(Option<&str>) + Send + Sync>;

/// `setSyncSpanLabelSink` of `src/main/diagnostics/event-loop-lag.ts`.
pub trait SpanLabels: Send + Sync {
    /// Puts a listener in place of the one before it, or takes it away.
    fn set_sync_span_label_sink(&self, sink: Option<SpanLabelSink>);
}

/// `EventLoopWatchdogOptions`
#[derive(Clone)]
pub struct EventLoopWatchdogOptions {
    /// Starts every line, such as `[pty-host]`.
    pub prefix: String,
    /// See [`HEARTBEAT_INTERVAL`].
    pub heartbeat_interval: Duration,
    /// See [`WATCHDOG_CHECK_INTERVAL`].
    pub check_interval: Duration,
    /// See [`WATCHDOG_HELD_CHECKS`].
    pub held_checks: u32,
    /// See [`WATCHDOG_NOT_SCHEDULED`].
    pub not_scheduled: Duration,
    /// Where the lines go. This process's stderr unless a test says otherwise.
    pub write: Arc<dyn Fn(&str) + Send + Sync>,
}

impl Default for EventLoopWatchdogOptions {
    fn default() -> Self {
        Self {
            prefix: "[retrieval-worker]".to_owned(),
            heartbeat_interval: HEARTBEAT_INTERVAL,
            check_interval: WATCHDOG_CHECK_INTERVAL,
            held_checks: WATCHDOG_HELD_CHECKS,
            not_scheduled: WATCHDOG_NOT_SCHEDULED,
            write: Arc::new(|line| {
                // With stderr gone the process is on its way out.
                let _ = std::io::stderr().write_all(line.as_bytes());
            }),
        }
    }
}

/// What the loop leaves for the thread to read.
#[derive(Default)]
struct Shared {
    heartbeat: AtomicU32,
    label: Mutex<String>,
}

/// `EventLoopWatchdog`
pub struct EventLoopWatchdog {
    running: Option<Running>,
}

struct Running {
    labels: Arc<dyn SpanLabels>,
    heartbeat: tokio::task::JoinHandle<()>,
    stop: mpsc::Sender<()>,
}

impl EventLoopWatchdog {
    /// `stop()`
    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        if let Some(running) = self.running.take() {
            running.heartbeat.abort();
            running.labels.set_sync_span_label_sink(None);
            // The thread may have ended already.
            let _ = running.stop.send(());
        }
    }
}

/// `startEventLoopWatchdog(options)`. It watches the tokio runtime it is called in, which has to run on one
/// thread: with more, the heartbeat goes on while a step holds one of them. The thread that cannot
/// start costs only the lines. The watchdog runs until [`EventLoopWatchdog::stop`], also when the value is
/// dropped, as in the original.
pub fn start_event_loop_watchdog(
    options: EventLoopWatchdogOptions,
    labels: Arc<dyn SpanLabels>,
) -> EventLoopWatchdog {
    let shared = Arc::new(Shared::default());
    let (stop, stopped) = mpsc::channel();
    let watched = Arc::clone(&shared);
    let (prefix, heartbeat_interval) = (options.prefix.clone(), options.heartbeat_interval);
    let started = thread::Builder::new()
        .name("event-loop-watchdog".to_owned())
        .spawn(move || watch(&options, &watched, &stopped));
    if let Err(error) = started {
        tracing::warn!("{prefix} event-loop watchdog did not start: {error}");
        return EventLoopWatchdog { running: None };
    }
    let labelled = Arc::clone(&shared);
    labels.set_sync_span_label_sink(Some(Arc::new(move |label| {
        let mut current = lock(&labelled.label);
        current.clear();
        let label = label.unwrap_or_default();
        current.push_str(&label[..label.floor_char_boundary(LABEL_BYTES)]);
    })));
    let heartbeat = tokio::spawn(async move {
        loop {
            tokio::time::sleep(heartbeat_interval).await;
            shared.heartbeat.fetch_add(1, Ordering::SeqCst);
        }
    });
    EventLoopWatchdog {
        running: Some(Running {
            labels,
            heartbeat,
            stop,
        }),
    }
}

fn watch(options: &EventLoopWatchdogOptions, shared: &Shared, stopped: &mpsc::Receiver<()>) {
    let started = Instant::now();
    let now_ms = || started.elapsed().as_secs_f64() * 1_000.0;
    let mut checks = Checks::new(options, shared.heartbeat.load(Ordering::SeqCst), now_ms());
    loop {
        match stopped.recv_timeout(options.check_interval) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) => return,
            // The value was dropped without a stop, and the watch goes on.
            Err(RecvTimeoutError::Disconnected) => thread::sleep(options.check_interval),
        }
        let beat = shared.heartbeat.load(Ordering::SeqCst);
        for line in checks.check(now_ms(), beat, || lock(&shared.label).clone()) {
            (options.write)(&line);
        }
    }
}

/// `WATCHDOG_THREAD_SOURCE`: what the thread decides at each look.
struct Checks {
    prefix: String,
    check_interval_ms: f64,
    held_checks: u32,
    not_scheduled_ms: f64,
    last_beat: u32,
    checks_without_beat: u32,
    reported: bool,
    last_check_at: f64,
}

impl Checks {
    fn new(options: &EventLoopWatchdogOptions, beat: u32, now_ms: f64) -> Self {
        Self {
            prefix: options.prefix.clone(),
            check_interval_ms: options.check_interval.as_secs_f64() * 1_000.0,
            held_checks: options.held_checks,
            not_scheduled_ms: options.not_scheduled.as_secs_f64() * 1_000.0,
            last_beat: beat,
            checks_without_beat: 0,
            reported: false,
            last_check_at: now_ms,
        }
    }

    /// The lines one look writes.
    fn check(&mut self, check_at: f64, beat: u32, label: impl FnOnce() -> String) -> Vec<String> {
        let mut lines = Vec::new();
        let late_ms = check_at - self.last_check_at - self.check_interval_ms;
        self.last_check_at = check_at;
        if late_ms >= self.not_scheduled_ms {
            // The whole time between the two looks, not only how late the second was.
            let seconds = rounded_seconds(late_ms + self.check_interval_ms);
            lines.push(format!(
                "{} {PROCESS_NOT_SCHEDULED_PHRASE} {seconds} s\n",
                self.prefix
            ));
        }
        if beat != self.last_beat {
            self.last_beat = beat;
            self.checks_without_beat = 0;
            self.reported = false;
            return lines;
        }
        self.checks_without_beat += 1;
        if self.reported || self.checks_without_beat < self.held_checks {
            return lines;
        }
        self.reported = true;
        let seconds = rounded_seconds(f64::from(self.checks_without_beat) * self.check_interval_ms);
        let label = label();
        let place = if label.is_empty() {
            "outside any labelled step".to_owned()
        } else {
            format!("in {label}")
        };
        lines.push(format!(
            "{} {EVENT_LOOP_HELD_PHRASE} {seconds} s {place}\n",
            self.prefix
        ));
        lines
    }
}

/// `Math.round(ms / 1000)`
fn rounded_seconds(milliseconds: f64) -> f64 {
    (milliseconds / 1_000.0 + 0.5).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_lines_of_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "watchdog-lines") {
            let options = EventLoopWatchdogOptions {
                prefix: "[model]".to_owned(),
                check_interval: Duration::from_millis(case.argument(0)),
                held_checks: case.argument(1),
                not_scheduled: Duration::from_millis(case.argument(2)),
                ..EventLoopWatchdogOptions::default()
            };
            let looks: Vec<(f64, u32, Option<String>)> = case.argument(3);
            let mut checks = Checks::new(&options, 0, 0.0);
            let lines: Vec<Vec<String>> = looks
                .iter()
                .map(|(at, beat, label)| {
                    checks.check(*at, *beat, || {
                        let label = label.clone().unwrap_or_default();
                        label[..label.floor_char_boundary(LABEL_BYTES)].to_owned()
                    })
                })
                .collect();
            case.assert_returns(&lines);
        }
    }

    #[derive(Default)]
    struct Labels(Mutex<Option<SpanLabelSink>>);

    impl SpanLabels for Labels {
        fn set_sync_span_label_sink(&self, sink: Option<SpanLabelSink>) {
            *lock(&self.0) = sink;
        }
    }

    #[tokio::test]
    async fn names_the_step_that_holds_the_loop_while_it_is_held() {
        let labels = Arc::new(Labels::default());
        let (written, lines) = mpsc::channel();
        let options = EventLoopWatchdogOptions {
            prefix: "[test]".to_owned(),
            heartbeat_interval: Duration::from_millis(5),
            check_interval: Duration::from_millis(20),
            held_checks: 4,
            not_scheduled: Duration::from_secs(3_600),
            write: Arc::new(move |line| written.send(line.to_owned()).unwrap()),
        };
        let watchdog = start_event_loop_watchdog(options, labels.clone());
        let sink = lock(&labels.0).clone().unwrap();
        sink(Some(&"é".repeat(LABEL_BYTES)));
        // Nothing yields to the runtime from here on, so its loop is held.
        let line = lines.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(
            line,
            format!(
                "[test] event loop held 0 s in {}\n",
                "é".repeat(LABEL_BYTES / 2)
            )
        );
        watchdog.stop();
        assert!(lock(&labels.0).is_none());
        // The thread lets go of its end once it has stopped.
        assert_eq!(
            lines.recv_timeout(Duration::from_secs(30)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    /// Set for the copy of this test program that does the writing.
    const WRITE: &str = "KANGENTIC_TEST_WRITES_A_WATCHDOG_LINE";

    /// The app reads a worker's stderr, so a line that goes elsewhere is lost.
    // runs-here: It starts this test program again, which writes one line and ends.
    #[test]
    fn writes_to_the_stderr_of_the_process_unless_told_otherwise() {
        if std::env::var_os(WRITE).is_some() {
            (EventLoopWatchdogOptions::default().write)("a held loop\n");
            return;
        }
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!("{module}::writes_to_the_stderr_of_the_process_unless_told_otherwise");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name.as_str(), "--exact", "--test-threads=1"])
            .env(WRITE, "1")
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&output.stderr);
        assert!(printed.contains("a held loop"), "{printed}");
    }
}
