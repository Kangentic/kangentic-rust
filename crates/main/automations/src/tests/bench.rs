//! Repeats a list of calls on the port, and compares what each asked of the app around it and what came back.
//! `fixtures/record/steps.ts` has the same for the original.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_database::Stamps;
use kangentic_shared_domain::js;
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::Database;
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::cases;
use crate::app::Failure;

pub(super) const NOW: &str = "2026-12-23T09:08:07.654Z";

/// A clock that a test moves, in milliseconds since 1970.
pub(super) struct TestClock(Cell<f64>);

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole number, not below zero"
)]
const fn whole_milliseconds(milliseconds: f64) -> Duration {
    Duration::from_millis(milliseconds as u64)
}

impl Clock for TestClock {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }

    fn elapsed(&self) -> Duration {
        whole_milliseconds(self.0.get())
    }
}

thread_local! {
    /// How many times the project's database is held right now.
    static HELD: Cell<usize> = const { Cell::new(0) };
}

struct Held(Rc<Connection>);

impl Deref for Held {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        HELD.set(HELD.get() - 1);
    }
}

/// The database as the app hands it out. [`Bench::settle`] checks that nothing keeps it while it waits.
pub(super) fn hold(connection: &Rc<Connection>) -> Database {
    HELD.set(HELD.get() + 1);
    let again = connection.clone();
    Database::new(Held(connection.clone()), move || Ok(hold(&again)))
}

struct Bell(AtomicBool);

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The time, the work that goes on, and the list of what was asked.
pub(super) struct Bench {
    clock: Rc<TestClock>,
    pub(super) timers: Rc<Timers>,
    ids: Cell<u32>,
    jobs: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    has_new: Cell<bool>,
    pub(super) log: RefCell<Vec<Value>>,
    /// What calls answered, by the number of the call.
    answers: RefCell<BTreeMap<usize, Value>>,
}

impl Background for Bench {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.jobs.borrow_mut().push(work);
        self.has_new.set(true);
    }
}

/// Ids count up from 1.
impl Stamps for Bench {
    fn now(&self) -> String {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of milliseconds"
        )]
        let now = self.clock.0.get() as i64;
        js::to_iso_string(jiff::Timestamp::from_millisecond(now).unwrap())
    }

    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.ids.get())
    }
}

/// What a call answers.
pub(super) enum Answer {
    /// `undefined`, at once.
    Nothing,
    /// At once.
    Now(Result<Value, Failure>),
    Later(LocalBoxFuture<'static, Result<Value, Failure>>),
}

impl Answer {
    pub(super) fn later(work: impl Future<Output = Result<Value, Failure>> + 'static) -> Self {
        Self::Later(Box::pin(work))
    }
}

/// The arguments of a call.
pub(super) struct Values<'a>(&'a [Value]);

impl<'a> Values<'a> {
    pub(super) const fn of(values: &'a [Value]) -> Self {
        Self(values)
    }

    /// An argument as the port's own type. A missing one is `null`.
    pub(super) fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("argument {index}, {value}: {error}"))
    }

    pub(super) fn text(&self, index: usize) -> String {
        self.get(index)
    }
}

/// Plain data with its keys in order.
pub(super) fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| js::compare_units(left, right));
            let members = members
                .into_iter()
                .map(|(key, member)| (key, sorted(member)));
            Value::Object(members.collect::<Map<_, _>>())
        }
        other => other,
    }
}

impl Bench {
    pub(super) fn new() -> Rc<Self> {
        let start: jiff::Timestamp = NOW.parse().unwrap();
        #[expect(clippy::cast_precision_loss, reason = "a date fits")]
        let clock = Rc::new(TestClock(Cell::new(start.as_millisecond() as f64)));
        Rc::new(Self {
            timers: Rc::new(Timers::new(clock.clone())),
            clock,
            ids: Cell::new(0),
            jobs: RefCell::default(),
            has_new: Cell::new(false),
            log: RefCell::default(),
            answers: RefCell::default(),
        })
    }

    /// Adds to the list of what was asked.
    pub(super) fn log(&self, event: Value) {
        self.log.borrow_mut().push(sorted(event));
    }

    /// The list of what was asked since the last look.
    pub(super) fn events(&self) -> Vec<Value> {
        self.log.take()
    }

    fn answered(&self, call: usize, event: Value) {
        self.answers.borrow_mut().insert(call, sorted(event));
    }

    /// Lets everything that can go on do so.
    pub(super) fn settle(&self) {
        let bell = Arc::new(Bell(AtomicBool::new(true)));
        let waker = Waker::from(bell.clone());
        let mut context = Context::from_waker(&waker);
        while bell.0.swap(false, Ordering::Relaxed) {
            for mut job in self.jobs.take() {
                if job.poll_unpin(&mut context).is_pending() {
                    self.jobs.borrow_mut().push(job);
                }
            }
            if self.has_new.take() {
                bell.0.store(true, Ordering::Relaxed);
            }
        }
        assert_eq!(HELD.get(), 0, "work that waits holds the database");
    }

    /// Lets time pass, and runs each timer at its own time, as Node's stand-in for timers does.
    pub(super) fn tick(&self, milliseconds: f64) {
        let end = self.clock.0.get() + milliseconds;
        let last = whole_milliseconds(end);
        while let Some(deadline) = self
            .timers
            .next_deadline()
            .filter(|deadline| *deadline <= last)
        {
            self.clock.0.set((deadline.as_secs_f64() * 1000.0).round());
            self.timers.run_due();
        }
        self.clock.0.set(end);
    }
}

/// Repeats every list of a recording. `app` makes the app of one list, and `call` makes one call on it.
pub(super) fn replay<World: DeserializeOwned, App>(
    fixture: &str,
    app: impl Fn(&Rc<Bench>, World) -> App,
    call: impl Fn(&App, &str, &Values<'_>) -> Answer,
) {
    for case in cases(fixture) {
        let bench = Bench::new();
        let app = app(&bench, case.argument(0));
        let mut recorded = Vec::new();
        for (index, step) in case.argument::<Vec<Vec<Value>>>(1).iter().enumerate() {
            let ended = move |result: Result<Value, Failure>| match result {
                Ok(Value::Null) => json!(["done", index]),
                Ok(value) => json!(["answer", index, value]),
                Err(error) => json!(["threw", index, error.to_string()]),
            };
            let values = Values(&step[1..]);
            match step[0].as_str().unwrap() {
                "tick" => bench.tick(values.get(0)),
                method => match call(&app, method, &values) {
                    Answer::Nothing => {}
                    Answer::Now(result) => bench.answered(index, ended(result)),
                    Answer::Later(work) => {
                        let log = bench.clone();
                        bench.spawn(Box::pin(
                            async move { log.answered(index, ended(work.await)) },
                        ));
                    }
                },
            }
            bench.settle();
            let mut events = bench.log.take();
            events.extend(bench.answers.take().into_values());
            recorded.push(Value::Array(events));
        }
        case.assert_returns(&recorded);
    }
}
