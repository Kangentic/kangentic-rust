//! A project's database for a test, as the recordings had it.
#![allow(dead_code, reason = "each test file uses a part of it")]
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_config::databases::ConnectionClosed;
use kangentic_config::outside::{Later, SyncWorkTimer};
use kangentic_database::{Stamps, project_in_memory};
use kangentic_retrieval_index::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::write_budget::WorkClock;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value, json};

/// The time the recordings were made at.
pub const NOW: &str = "2026-12-24T09:08:07.654Z";

pub struct RecordedStamps;

impl Stamps for RecordedStamps {
    fn now(&self) -> String {
        NOW.to_owned()
    }

    fn new_id(&self) -> String {
        static MADE: AtomicU32 = AtomicU32::new(0);
        format!("id-{}", MADE.fetch_add(1, Ordering::Relaxed))
    }
}

/// One connection, which a test can close while work waits.
#[derive(Clone)]
pub struct Shared(Arc<Mutex<Option<Connection>>>);

impl Shared {
    /// An empty project with the app's own tables.
    pub fn project() -> Self {
        let connection = project_in_memory(&RecordedStamps).unwrap();
        Self(Arc::new(Mutex::new(Some(connection))))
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
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        work(held.as_ref().ok_or(ConnectionClosed)?)
    }
}

/// Knows the project `p`, and no other.
impl ProjectDatabases for Shared {
    type Database = Self;

    fn open(&self, project_id: &str) -> Option<Self> {
        (project_id == "p").then(|| self.clone())
    }
}

pub fn no_timer() -> SyncWorkTimer {
    Arc::new(|_, _| {})
}

/// A clock that stands still. It counts how often others were let go first.
#[derive(Default)]
pub struct StillClock {
    pub yields: AtomicU64,
}

impl WorkClock for StillClock {
    fn now(&self) -> f64 {
        0.0
    }

    fn sleep(&self, _: f64) -> Later<()> {
        self.yield_turn()
    }

    fn yield_turn(&self) -> Later<()> {
        self.yields.fetch_add(1, Ordering::Relaxed);
        Box::pin(tokio::task::yield_now())
    }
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
