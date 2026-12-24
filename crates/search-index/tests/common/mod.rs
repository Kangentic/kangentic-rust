//! A project's database for a test, and a clock the test moves.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_app_config::databases::ConnectionClosed;
use kangentic_app_config::outside::{Later, SyncWorkTimer};
use kangentic_database::{Stamps, project_in_memory};
use kangentic_search_index::connection::{IndexDatabase, IndexError};
use kangentic_search_index::write_budget::WorkClock;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value, json};

/// The time the recordings were made at.
pub struct RecordedStamps;

impl Stamps for RecordedStamps {
    fn now(&self) -> String {
        "2026-12-24T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        static MADE: AtomicU32 = AtomicU32::new(0);
        format!("id-{}", MADE.fetch_add(1, Ordering::Relaxed))
    }
}

/// One connection, which a test can close while work waits.
pub struct Shared(Mutex<Option<Connection>>);

impl Shared {
    pub fn new(connection: Connection) -> Self {
        Self(Mutex::new(Some(connection)))
    }

    /// An empty project with the app's own tables.
    pub fn project() -> Self {
        Self::new(project_in_memory(&RecordedStamps).unwrap())
    }

    pub fn close(&self) {
        self.0.lock().unwrap().take();
    }

    /// Work that cannot fail.
    pub fn on<T>(&self, work: impl FnOnce(&Connection) -> T) -> T {
        self.with(|connection| Ok(work(connection))).unwrap()
    }
}

impl IndexDatabase for Shared {
    fn with<T>(&self, work: impl FnOnce(&Connection) -> Result<T, IndexError>) -> Result<T, IndexError> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        work(held.as_ref().ok_or(ConnectionClosed)?)
    }
}

pub fn no_timer() -> SyncWorkTimer {
    Arc::new(|_, _| {})
}

/// The rows of a query, as better-sqlite3 returns them.
pub fn query(connection: &Connection, sql: &str) -> rusqlite::Result<Value> {
    let mut statement = connection.prepare(sql)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut members = Map::new();
        for (index, column) in columns.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            members.insert(column.clone(), value);
        }
        Ok(Value::Object(members))
    })?;
    Ok(Value::Array(rows.collect::<Result<_, _>>()?))
}

/// A clock that stands still until something sleeps. Then it jumps to the first one that is due.
#[derive(Clone, Default)]
pub struct Timeline(Arc<Mutex<TimelineState>>);

#[derive(Default)]
struct TimelineState {
    now: f64,
    sleepers: Vec<(f64, tokio::sync::oneshot::Sender<()>)>,
}

impl Timeline {
    pub fn advance(&self, ms: f64) {
        self.0.lock().unwrap().now += ms;
    }

    /// Runs what was spawned until `done`, or until nothing sleeps.
    #[expect(clippy::panic, reason = "a helper of a test fails it by panicking")]
    pub async fn run(&self, done: impl Fn() -> bool) {
        for _ in 0..100_000 {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            if done() {
                return;
            }
            let mut state = self.0.lock().unwrap();
            let first = (0..state.sleepers.len())
                .min_by(|left, right| state.sleepers[*left].0.total_cmp(&state.sleepers[*right].0));
            let Some(first) = first else {
                return;
            };
            let (at, sleeper) = state.sleepers.remove(first);
            state.now = state.now.max(at);
            let _ = sleeper.send(());
        }
        panic!("it never ended");
    }
}

impl WorkClock for Timeline {
    fn now(&self) -> f64 {
        self.0.lock().unwrap().now
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let mut state = self.0.lock().unwrap();
        let at = state.now + ms;
        state.sleepers.push((at, sender));
        Box::pin(async move {
            let _ = receiver.await;
        })
    }

    fn yield_turn(&self) -> Later<()> {
        Box::pin(tokio::task::yield_now())
    }
}
