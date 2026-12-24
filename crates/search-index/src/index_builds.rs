//! The indexes the search worker builds itself, while nobody writes (`index-builds.ts`).
//!
//! Building one over a large table holds the write lock for a quarter of a second. At the start of a project
//! the app would wait for that with its own first writes.

use std::time::Instant;

use kangentic_app_config::outside::SyncWorkTimer;
use rusqlite::Connection;

use crate::connection::{IndexDatabase, IndexError};
use crate::timed_slices::time_sync_work;
use crate::write_budget::{WorkClock, data_version};

/// An index, and what builds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetrievalIndex {
    pub name: &'static str,
    pub sql: &'static str,
}

pub const RETRIEVAL_INDEXES: [RetrievalIndex; 4] = [
    RetrievalIndex {
        name: "idx_memory_chunks_doc_embedded",
        sql: "CREATE INDEX IF NOT EXISTS idx_memory_chunks_doc_embedded ON memory_chunks(corpus, doc_id, embedded_model)",
    },
    RetrievalIndex {
        name: "idx_memory_chunks_task",
        sql: "CREATE INDEX IF NOT EXISTS idx_memory_chunks_task ON memory_chunks(task_id)",
    },
    RetrievalIndex {
        name: "idx_memory_chunks_corpus",
        sql: "CREATE INDEX IF NOT EXISTS idx_memory_chunks_corpus ON memory_chunks(corpus)",
    },
    RetrievalIndex {
        name: "idx_memory_chunks_pending",
        sql: "CREATE INDEX IF NOT EXISTS idx_memory_chunks_pending ON memory_chunks(embedded_model, corpus)",
    },
];

/// How long nobody else may have written before a database counts as quiet.
pub const QUIET_MS: f64 = 2_000.0;
pub const QUIET_POLL_MS: f64 = 250.0;
/// How long to wait for that at most.
pub const QUIET_CAP_MS: f64 = 600_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuietGateTiming {
    pub quiet_ms: f64,
    pub poll_ms: f64,
    pub cap_ms: f64,
}

impl Default for QuietGateTiming {
    fn default() -> Self {
        Self {
            quiet_ms: QUIET_MS,
            poll_ms: QUIET_POLL_MS,
            cap_ms: QUIET_CAP_MS,
        }
    }
}

/// Why the wait for a quiet database ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuietWait {
    Quiet,
    /// It never was quiet for long enough.
    Cap,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuiltIndex {
    pub name: &'static str,
    pub ms: f64,
    /// Never [`QuietWait::Stopped`].
    pub after: QuietWait,
}

/// The indexes this database does not have yet.
///
/// # Errors
/// When the database does not answer.
pub fn missing_retrieval_indexes(connection: &Connection) -> rusqlite::Result<Vec<RetrievalIndex>> {
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'memory_chunks'")?;
    let present: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(RETRIEVAL_INDEXES
        .into_iter()
        .filter(|index| !present.iter().any(|name| name == index.name))
        .collect())
}

/// Builds the index, and returns how many milliseconds that took.
///
/// # Errors
/// When the index cannot be built.
pub fn build_retrieval_index(
    connection: &Connection,
    index: RetrievalIndex,
    timer: &SyncWorkTimer,
) -> rusqlite::Result<f64> {
    let started_at = Instant::now();
    time_sync_work(timer, "index:build", || connection.execute_batch(index.sql))?;
    Ok((started_at.elapsed().as_secs_f64() * 1000.0).round())
}

/// Waits until no other connection has written for a while. This connection's own writes do not count.
///
/// # Errors
/// When the database does not answer, or was closed while `should_continue` still says to go on.
pub async fn wait_for_quiet_database(
    database: &impl IndexDatabase,
    clock: &dyn WorkClock,
    should_continue: impl Fn() -> bool,
    timing: QuietGateTiming,
) -> Result<QuietWait, IndexError> {
    let read_version = || database.with(|connection| Ok(data_version(connection)?));
    let started_at = clock.now();
    let mut version = read_version()?;
    let mut quiet_since = started_at;
    loop {
        if !should_continue() {
            return Ok(QuietWait::Stopped);
        }
        let current = clock.now();
        if current - quiet_since >= timing.quiet_ms {
            return Ok(QuietWait::Quiet);
        }
        if current - started_at >= timing.cap_ms {
            return Ok(QuietWait::Cap);
        }
        clock.sleep(timing.poll_ms).await;
        if !should_continue() {
            return Ok(QuietWait::Stopped);
        }
        let next = read_version()?;
        if next != version {
            version = next;
            quiet_since = clock.now();
        }
    }
}

/// Builds each index that is missing, and waits for a quiet database before every one.
///
/// # Errors
/// When the database does not answer, or an index cannot be built.
pub async fn build_missing_indexes_when_quiet(
    database: &impl IndexDatabase,
    clock: &dyn WorkClock,
    should_continue: impl Fn() -> bool,
    timing: QuietGateTiming,
    timer: &SyncWorkTimer,
) -> Result<Vec<BuiltIndex>, IndexError> {
    let mut built = Vec::new();
    for index in database.with(|connection| Ok(missing_retrieval_indexes(connection)?))? {
        let after = wait_for_quiet_database(database, clock, &should_continue, timing).await?;
        if after == QuietWait::Stopped {
            break;
        }
        let ms = database.with(|connection| Ok(build_retrieval_index(connection, index, timer)?))?;
        built.push(BuiltIndex {
            name: index.name,
            ms,
            after,
        });
    }
    Ok(built)
}
