//! What the tests of this crate share: a main thread whose time moves only when the test says so, and a list
//! of everything that happened on it.

pub mod agent;
pub mod disk;
pub mod engine_replay;
pub mod host;
pub mod outside;
pub mod shutdown;
pub mod thrown;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails,
};
use kangentic_pty_lifecycle::main_thread::{MainThread, SessionFiles, Tasks};
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// When every story starts, as the recordings do.
pub const START_MS: u64 = 1_700_000_000_000;

/// Milliseconds since the start, which the log reads from any thread.
#[derive(Clone, Default)]
pub struct ManualClock(Arc<AtomicU64>);

impl Clock for ManualClock {
    fn now_ms(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a moment is within 2^53")]
        let now = (START_MS + self.milliseconds()) as f64;
        now
    }

    fn elapsed(&self) -> Duration {
        Duration::from_millis(self.milliseconds())
    }
}

impl ManualClock {
    pub fn milliseconds(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Less than this much of a millisecond only says which timer was set first.
const ORDER_NANOSECONDS: u64 = 100_000;

/// The clock of the timers. In JavaScript the promises that one timer lets go on do so before the next timer runs,
/// also when both are due at the same moment. So here no two timers are due at quite the same time.
#[derive(Default)]
struct TimerClock {
    clock: ManualClock,
    timers_set: Cell<u64>,
    /// The timer to run now.
    due: Cell<Option<Duration>>,
}

impl Clock for TimerClock {
    fn now_ms(&self) -> f64 {
        self.clock.now_ms()
    }

    fn elapsed(&self) -> Duration {
        self.due.take().unwrap_or_else(|| {
            let set_before = self.timers_set.get() + 1;
            assert!(set_before < ORDER_NANOSECONDS, "a story sets fewer timers");
            self.timers_set.set(set_before);
            self.clock.elapsed() + Duration::from_nanos(set_before)
        })
    }
}

/// What happened in a story, in order. Each entry starts with its time.
#[derive(Clone)]
pub struct StoryLog {
    pub clock: ManualClock,
    entries: Arc<Mutex<Vec<Value>>>,
}

impl StoryLog {
    /// Notes a list, with the time ahead of it.
    pub fn note(&self, entry: Value) {
        let Value::Array(mut values) = entry else {
            panic!("an entry is a list");
        };
        values.insert(0, json!(self.clock.milliseconds()));
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Value::Array(values));
    }

    /// The entries since the last call.
    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut *self.entries.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Runs `body`, and notes every line it logs.
    ///
    /// Every other thread of the program has a listener too, whose lines nobody reads. Without it, a test
    /// that reaches a log line first makes `tracing` remember for all threads that nobody listens.
    pub fn with_lines<T>(&self, body: impl FnOnce() -> T) -> T {
        let _listening = self.listen();
        body()
    }

    /// [`Self::with_lines`], until the answer is dropped.
    pub fn listen(&self) -> tracing::subscriber::DefaultGuard {
        static EVERY_THREAD_LISTENS: Once = Once::new();
        EVERY_THREAD_LISTENS
            .call_once(|| tracing::subscriber::set_global_default(Lines(None)).unwrap());
        tracing::subscriber::set_default(Lines(Some(self.clone())))
    }
}

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

/// Notes every line, or keeps none.
struct Lines(Option<StoryLog>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if let Some(log) = &self.0 {
            let mut message = Message(String::new());
            event.record(&mut message);
            log.note(json!(["log", message.0]));
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Reads a field that is there but `null` as `Some(None)`.
pub fn present<'de, T, D>(value: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(value).map(Some)
}

/// Notes every report.
struct LoggedReports(StoryLog);

impl ErrorReports for LoggedReports {
    fn report_handled_error(&self, error: &Caught, mut details: ReportDetails) -> bool {
        // The reporter adds these two, and the recorder looks ahead of it.
        for tag in ["source", "error_name"] {
            details.tags.shift_remove(tag);
        }
        self.0
            .note(json!(["report", error.error().name, details.tags]));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The session manager's reporter, into the log.
pub fn session_manager_reporter(log: &StoryLog) -> Arc<ChokepointReporter> {
    let reports = Arc::new(LoggedReports(log.clone()));
    Arc::new(crate::reports::session_manager_reporter(reports))
}

#[derive(Default)]
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Tasks that wait until the test runs them.
#[derive(Default)]
struct FakeTasks {
    tasks: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    woken: Arc<Woken>,
    /// Tokio runs them, together with those that other crates start on it.
    is_on_local_set: bool,
}

impl Tasks for FakeTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        if self.is_on_local_set {
            tokio::task::spawn_local(task);
            return;
        }
        self.tasks.borrow_mut().push(task);
        self.woken.0.store(true, Ordering::Relaxed);
    }

    /// No file work answers within the call.
    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        if self.is_on_local_set {
            tokio::task::spawn_local(async move { work() });
            return;
        }
        work();
    }
}

impl FakeTasks {
    /// Lets every task go on until it waits for something.
    fn settle(&self) {
        let waker = Waker::from(self.woken.clone());
        while self.woken.0.swap(false, Ordering::Relaxed) {
            let mut running = self.tasks.take();
            running.retain_mut(|task| {
                task.as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            });
            // A task can have started others.
            let started = self.tasks.replace(running);
            self.tasks.borrow_mut().extend(started);
        }
    }
}

/// Nothing here watches a file.
struct NoWatches;

impl FileWatches for NoWatches {
    fn watch(&self, _path: &str, _listener: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Lets every task of the `LocalSet` go on until it waits for something. Tokio's paused clock moves only when
/// nothing else can run.
pub async fn rest() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

pub struct FakeMain {
    files: Arc<dyn SessionFiles>,
    clock: Rc<TimerClock>,
    tasks: Rc<FakeTasks>,
    pub timers: Rc<Timers>,
    pub log: StoryLog,
}

impl FakeMain {
    pub fn new() -> Self {
        Self::on(Arc::new(disk::MemoryDisk::default()))
    }

    pub fn on(files: Arc<dyn SessionFiles>) -> Self {
        let clock = Rc::new(TimerClock::default());
        Self {
            files,
            tasks: Rc::default(),
            timers: Rc::new(Timers::new(clock.clone())),
            log: StoryLog {
                clock: clock.clock.clone(),
                entries: Arc::default(),
            },
            clock,
        }
    }

    /// Its tasks run on the `LocalSet` of the test, whose clock has to be paused.
    pub fn on_local_set(files: Arc<dyn SessionFiles>) -> Self {
        Self {
            tasks: Rc::new(FakeTasks {
                is_on_local_set: true,
                ..FakeTasks::default()
            }),
            ..Self::on(files)
        }
    }

    pub fn main(&self) -> MainThread {
        MainThread {
            timers: self.timers.clone(),
            tasks: self.tasks.clone(),
            files: self.files.clone(),
            watches: Rc::new(NoWatches),
        }
    }

    /// Lets the time pass from timer to timer, and every task go on as far as it can at each.
    pub fn advance(&self, milliseconds: u64) {
        self.tasks.settle();
        let end = self.clock.clock.milliseconds() + milliseconds;
        while self.run_next(end) {
            self.tasks.settle();
        }
        self.move_to(end);
    }

    /// [`Self::advance`] on a `LocalSet`.
    pub async fn advance_on_local_set(&self, milliseconds: u64) {
        rest().await;
        let end = self.clock.clock.milliseconds() + milliseconds;
        while self.run_next(end) {
            rest().await;
        }
        self.move_to(end);
    }

    /// Runs the next timer that is due up to `end`, alone.
    fn run_next(&self, end: u64) -> bool {
        let Some(deadline) = self.timers.next_deadline() else {
            return false;
        };
        // A timer for a part of a millisecond runs at the next whole one.
        let order = Duration::from_nanos(ORDER_NANOSECONDS);
        let moment = deadline
            .saturating_sub(order)
            .as_nanos()
            .div_ceil(1_000_000);
        let moment = u64::try_from(moment).unwrap();
        if moment > end {
            return false;
        }
        self.move_to(moment);
        self.clock.due.set(Some(deadline));
        self.timers.run_due();
        true
    }

    fn move_to(&self, milliseconds: u64) {
        self.clock
            .clock
            .0
            .fetch_max(milliseconds, Ordering::Relaxed);
    }
}
