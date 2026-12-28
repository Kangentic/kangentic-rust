//! What both adapters need to read the database an agent's CLI keeps for itself.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_agent_common::files::Files;
use kangentic_shared_types::{Number, PerToolStat};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};

/// Opens a CLI's own database. The app never makes one.
pub trait AgentDatabases: Send + Sync {
    /// The file has to be there.
    ///
    /// # Errors
    /// What `SQLite` says about the file.
    fn open_read_only(&self, path: &str) -> rusqlite::Result<Connection>;

    /// The file has to be there.
    ///
    /// # Errors
    /// What `SQLite` says about the file.
    fn open_writable(&self, path: &str) -> rusqlite::Result<Connection>;
}

/// The databases on this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemDatabases;

impl AgentDatabases for SystemDatabases {
    fn open_read_only(&self, path: &str) -> rusqlite::Result<Connection> {
        Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
    }

    fn open_writable(&self, path: &str) -> rusqlite::Result<Connection> {
        Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
    }
}

/// `timeSyncWork(label, work)`, which a later crate owns: runs the work and notes how long it held its thread.
/// It has to call `work` once.
pub type TimeSyncWork = Arc<dyn Fn(&str, &mut dyn FnMut()) + Send + Sync>;

/// A [`TimeSyncWork`] that only runs the work.
#[must_use]
pub fn untimed() -> TimeSyncWork {
    Arc::new(|_, work| work())
}

/// What a reader of a CLI's database is made from.
#[derive(Clone)]
pub struct StoreAccess {
    pub files: Arc<dyn Files>,
    pub databases: Arc<dyn AgentDatabases>,
    pub time_sync_work: TimeSyncWork,
}

impl StoreAccess {
    /// Runs `work` under `label`. `fallback` is the answer when the timer did not run it.
    pub fn timed<T>(&self, label: &str, fallback: T, work: impl FnOnce() -> T) -> T {
        let mut work = Some(work);
        let mut answer = None;
        (self.time_sync_work)(label, &mut || {
            if let Some(work) = work.take() {
                answer = Some(work());
            }
        });
        answer.unwrap_or(fallback)
    }
}

/// The time a count is about: from `since_ms`, and before `until_ms`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TimeWindow {
    pub since_ms: Option<Number>,
    pub until_ms: Option<Number>,
}

impl TimeWindow {
    pub fn holds(self, time: Number) -> bool {
        self.since_ms.is_none_or(|since| time >= since)
            && self.until_ms.is_none_or(|until| time < until)
    }
}

/// How often a tool was called. A CLI's database does not say how long a call took.
pub fn tool_stat(name: &str, call_count: u32, result_tokens: Option<Number>) -> PerToolStat {
    PerToolStat {
        tool_name: name.to_owned(),
        call_count: Number::from(call_count),
        total_duration_ms: Number::ZERO,
        interrupted_count: Number::ZERO,
        waited_count: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
        result_tokens,
    }
}

/// The failures that were logged, so that a database read every few seconds says each one once.
#[derive(Debug, Default)]
pub struct LoggedOnce(Mutex<HashSet<String>>);

impl LoggedOnce {
    /// Whether nobody asked with this key before.
    pub fn is_new(&self, key: String) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key)
    }
}

/// A column's value by name. A column the table does not have reads as `NULL`, as in a row of JavaScript.
fn value<'row>(row: &'row Row<'_>, name: &str) -> rusqlite::Result<ValueRef<'row>> {
    match row.get_ref(name) {
        Err(rusqlite::Error::InvalidColumnName(_)) => Ok(ValueRef::Null),
        other => other,
    }
}

/// `typeof row.name === 'string' ? row.name : null`
pub fn text_column(row: &Row<'_>, name: &str) -> rusqlite::Result<Option<String>> {
    Ok(match value(row, name)? {
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    })
}

/// `typeof row.name === 'number' ? row.name : null`
pub fn number_column(row: &Row<'_>, name: &str) -> rusqlite::Result<Option<Number>> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "better-sqlite3 answers an f64 for every integer"
    )]
    Ok(match value(row, name)? {
        ValueRef::Integer(number) => Some(Number::new(number as f64)),
        ValueRef::Real(number) => {
            Some(Number::new(number)).filter(|number| number.get().is_finite())
        }
        _ => None,
    })
}
