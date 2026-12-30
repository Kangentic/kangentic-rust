//! What the tests of this crate share.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use futures_util::stream::FuturesUnordered;
use futures_util::{FutureExt as _, StreamExt as _};
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_pty_lifecycle::main_thread::Tasks;
use serde_json::Value;

/// A clock that moves when the test says so.
pub struct ManualClock {
    start_ms: i64,
    passed_ms: Cell<u64>,
}

impl ManualClock {
    pub fn at(start_ms: i64) -> Rc<Self> {
        Rc::new(Self {
            start_ms,
            passed_ms: Cell::new(0),
        })
    }

    pub fn now(&self) -> i64 {
        self.start_ms + i64::try_from(self.passed_ms.get()).unwrap()
    }

    /// Lets time pass, and runs each timer at its own moment.
    pub fn pass(&self, timers: &Timers, time_ms: u64) {
        let end = self.passed_ms.get() + time_ms;
        while let Some(next) = timers.next_deadline() {
            let next = u64::try_from(next.as_millis()).unwrap();
            if next > end {
                break;
            }
            self.passed_ms.set(next.max(self.passed_ms.get()));
            timers.run_due();
        }
        self.passed_ms.set(end);
    }
}

impl Clock for ManualClock {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time of today is far below the limit"
    )]
    fn now_ms(&self) -> f64 {
        self.now() as f64
    }

    fn elapsed(&self) -> Duration {
        Duration::from_millis(self.passed_ms.get())
    }
}

/// Runs each task to its end when it is spawned. A task that would wait fails the test.
pub struct NowTasks;

impl Tasks for NowTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        task.now_or_never().expect("the task waits for something");
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}

/// Keeps each task until the test runs them all as far as they go.
#[derive(Default)]
pub struct QueuedTasks {
    new: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    waiting: RefCell<FuturesUnordered<LocalBoxFuture<'static, ()>>>,
}

impl QueuedTasks {
    pub fn run(&self) {
        let mut waiting = self.waiting.borrow_mut();
        loop {
            waiting.extend(self.new.take());
            let went_on = waiting.next().now_or_never().flatten().is_some();
            if !went_on && self.new.borrow().is_empty() {
                break;
            }
        }
    }
}

impl Tasks for QueuedTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.new.borrow_mut().push(task);
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}

/// What the original returned in each case of a recording, for a test that compares only a part of it. A value that is
/// `undefined` is `null`, and as the member of an object it is missing.
pub fn recorded_outputs(recording: &str) -> Vec<Value> {
    let file = format!("{}/fixtures/{recording}.json", env!("CARGO_MANIFEST_DIR"));
    let recording: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let cases = recording["cases"].as_array().unwrap();
    cases.iter().map(|case| plain(&case["output"])).collect()
}

fn plain(recorded: &Value) -> Value {
    let is_undefined = |value: &Value| value["$js"] == "undefined";
    match recorded {
        undefined if is_undefined(undefined) => Value::Null,
        Value::Array(items) => items.iter().map(plain).collect(),
        Value::Object(members) => {
            let there = members.iter().filter(|(_, value)| !is_undefined(value));
            Value::Object(
                there
                    .map(|(name, value)| (name.clone(), plain(value)))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

/// Keeps the messages of the log, or none.
struct Lines(Option<Log>);

pub type Log = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

struct Message(String);

impl tracing::field::Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        if let Some(lines) = &self.0 {
            let mut message = Message(String::new());
            event.record(&mut message);
            lines.lock().unwrap().push(message.0);
        }
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// What this thread writes to the log from here on, as long as the guard lives.
pub fn listen() -> (tracing::subscriber::DefaultGuard, Log) {
    static EVERY_THREAD_LISTENS: std::sync::Once = std::sync::Once::new();
    EVERY_THREAD_LISTENS.call_once(|| {
        // With one for the whole program no line is skipped for good by a thread that did not listen.
        // Another may have been set already, which serves as well.
        let _ = tracing::subscriber::set_global_default(Lines(None));
    });
    let lines = Log::default();
    kangentic_port_fixtures::keep_every_line();
    let listening = tracing::subscriber::set_default(Lines(Some(lines.clone())));
    (listening, lines)
}
