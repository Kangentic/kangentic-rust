//! A main thread on a clock that a test moves by hand, and a project's database in memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_executor::LocalPool;
use futures_util::task::LocalSpawnExt;
use kangentic_activity_tracking::local_time::iso_text;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_database::{Stamps, project_in_memory_of_0_74_0};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_types::Number;
use kangentic_transition_engine::main_thread::{Listening, MainThread};
use kangentic_transition_engine::project_rows::ProjectRows;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Metadata, Subscriber};

use super::cleanup_world::NOW_MS;

#[derive(Default)]
struct HandClock {
    now: Cell<Duration>,
}

impl Clock for HandClock {
    fn now_ms(&self) -> f64 {
        self.now.get().as_secs_f64() * 1000.0
    }

    fn elapsed(&self) -> Duration {
        self.now.get()
    }
}

pub struct TestThread {
    clock: Rc<HandClock>,
    pool: RefCell<LocalPool>,
    pub main: MainThread,
}

impl TestThread {
    pub fn starting_at(milliseconds: u64) -> Self {
        let clock = Rc::new(HandClock::default());
        clock.now.set(Duration::from_millis(milliseconds));
        let pool = LocalPool::new();
        let spawner = pool.spawner();
        let main = MainThread {
            timers: Rc::new(Timers::new(clock.clone())),
            spawn: Rc::new(move |work| spawner.spawn_local(work).unwrap()),
        };
        Self {
            clock,
            pool: RefCell::new(pool),
            main,
        }
    }

    pub fn now(&self) -> Number {
        now_of(&self.main.timers)
    }

    /// Runs all that can go on, and what is due on the way, each at its own time.
    pub fn advance(&self, milliseconds: u64) {
        let end = self.clock.now.get() + Duration::from_millis(milliseconds);
        self.pool.borrow_mut().run_until_stalled();
        while let Some(deadline) = self.main.timers.next_deadline().filter(|at| *at <= end) {
            self.clock.now.set(deadline.max(self.clock.now.get()));
            self.main.timers.run_due();
            self.pool.borrow_mut().run_until_stalled();
        }
        self.clock.now.set(end);
    }
}

pub fn now_of(timers: &Timers) -> Number {
    Number::new(timers.now_ms().round())
}

/// Runs the work to its end, also what waits for the disk.
pub fn wait_for<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(work)
}

/// What happened, in order.
#[derive(Clone, Default)]
pub struct Log(Rc<RefCell<Vec<Value>>>);

impl Log {
    pub fn push(&self, entry: Value) {
        self.0.borrow_mut().push(entry);
    }

    pub fn take(&self) -> Vec<Value> {
        self.0.take()
    }
}

type Numbered<Listener> = Vec<(u64, Rc<Listener>)>;

/// The listeners of one event.
pub struct Event<Listener: ?Sized>(Rc<RefCell<Numbered<Listener>>>, Cell<u64>);

impl<Listener: ?Sized> Default for Event<Listener> {
    fn default() -> Self {
        Self(Rc::default(), Cell::new(0))
    }
}

struct Listens<Listener: ?Sized>(Rc<RefCell<Numbered<Listener>>>, u64);

impl<Listener: ?Sized> Drop for Listens<Listener> {
    fn drop(&mut self) {
        let mut listeners = self.0.borrow_mut();
        let index = listeners.iter().position(|(number, _)| *number == self.1);
        let removed = index.map(|index| listeners.remove(index));
        drop(listeners);
        drop(removed);
    }
}

impl<Listener: ?Sized + 'static> Event<Listener> {
    pub fn listen(&self, listener: Rc<Listener>) -> Listening {
        self.1.set(self.1.get() + 1);
        self.0.borrow_mut().push((self.1.get(), listener));
        Box::new(Listens(Rc::clone(&self.0), self.1.get()))
    }

    pub fn listeners(&self) -> Vec<Rc<Listener>> {
        let listeners = self.0.borrow();
        listeners
            .iter()
            .map(|(_, listener)| Rc::clone(listener))
            .collect()
    }
}

/// Ids that count up from 1, as in a recording. A clone goes on with the same count.
#[derive(Clone, Default)]
pub struct CountedStamps {
    count: Rc<Cell<u32>>,
    /// How long ago the story began, in milliseconds.
    waited: Rc<Cell<u32>>,
}

impl CountedStamps {
    pub fn wait(&self, milliseconds: u32) {
        self.waited.set(self.waited.get() + milliseconds);
    }
}

impl Stamps for CountedStamps {
    fn now(&self) -> String {
        let now = Duration::from_millis(NOW_MS + u64::from(self.waited.get()));
        iso_text(now.as_secs_f64() * 1000.0).unwrap()
    }

    fn new_id(&self) -> String {
        self.count.set(self.count.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.count.get())
    }
}

pub struct TestRows {
    connection: Connection,
    pub stamps: CountedStamps,
}

impl TestRows {
    pub fn with_rows(statements: &[String]) -> Rc<Self> {
        let stamps = CountedStamps::default();
        let connection = project_in_memory_of_0_74_0(&stamps).unwrap();
        let rows = Self { connection, stamps };
        for statement in statements {
            rows.execute(statement);
        }
        Rc::new(rows)
    }

    pub fn execute(&self, statement: &str) {
        self.connection.execute_batch(statement).unwrap();
    }
}

impl ProjectRows for TestRows {
    fn with(
        &self,
        work: &mut dyn FnMut(&Connection, &dyn Stamps) -> Result<(), RepositoryError>,
    ) -> Result<(), RepositoryError> {
        work(&self.connection, &self.stamps)
    }
}

/// Every row of a query, each with its columns by name.
pub fn select(rows: &TestRows, query: &str) -> Vec<Value> {
    let read = |connection: &rusqlite::Connection| -> rusqlite::Result<Vec<Value>> {
        let mut statement = connection.prepare(query)?;
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let rows = statement.query_map([], |row| {
            let columns = columns.iter().enumerate().map(|(index, name)| {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(number) => json!(number),
                    ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                    other => panic!("{name} is {other:?}"),
                };
                Ok((name.clone(), value))
            });
            columns
                .collect::<rusqlite::Result<Map<_, _>>>()
                .map(Value::Object)
        })?;
        rows.collect()
    };
    let rows: &dyn ProjectRows = rows;
    rows.read(|connection, _| Ok(read(connection).unwrap()))
        .unwrap()
}

/// A value that may be `null`, apart from one that is missing.
pub fn stated<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(value).map(Some)
}

/// The lines this thread writes to the log, each behind its level.
pub struct Written {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

impl Written {
    pub fn listen() -> Self {
        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::default();
        Self {
            _listening: tracing::subscriber::set_default(Lines(Arc::clone(&lines))),
            lines,
        }
    }

    /// The lines since the last call.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.lock().unwrap())
    }
}

/// Fails when a line is not among the written ones. `%` at the end of `line` stands for any rest.
pub fn assert_written(lines: &[String], line: &str) {
    let found = match line.strip_suffix('%') {
        Some(start) => lines.iter().any(|one| one.starts_with(start)),
        None => lines.iter().any(|one| one == line),
    };
    assert!(found, "{line}\nis not in\n{}", lines.join("\n"));
}

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

struct Lines(Arc<Mutex<Vec<String>>>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        let line = format!("{} {}", event.metadata().level(), message.0);
        self.0.lock().unwrap().push(line);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
