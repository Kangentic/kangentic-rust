//! A project's connection, for work that comes back to it, and what is remembered with one.
//!
//! The original keeps what it knows of a connection in `WeakMap`s, so it is gone when the connection is.
//! [`ConnectionState`] is held by `SQLite` itself instead: a function of the connection's own answers with its
//! number, and `SQLite` drops that function when the connection closes. The connection's address would not do,
//! because the next connection can get the same one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use kangentic_config::databases::{ConnectionClosed, DatabaseHandle, Databases};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;

use crate::store::vec::VecLayout;
use crate::store::write_budget::Budget;

/// Why the index could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("{}", kangentic_database::sqlite_message(.0))]
    Sqlite(#[from] rusqlite::Error),
    /// The project was closed while the work waited.
    #[error(transparent)]
    Closed(#[from] ConnectionClosed),
}

/// A project's database for work that waits in between, such as a purge that lets others write.
///
/// It gives the connection for one piece of work at a time, so nothing holds it across an `.await`.
pub trait IndexDatabase: Send + Sync {
    /// # Errors
    /// [`IndexError::Closed`] when the database was closed since, and what `work` returned.
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError>;
}

impl IndexDatabase for DatabaseHandle {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        let connection = self.connection()?;
        work(&connection)
    }
}

/// The databases of the projects.
pub trait ProjectDatabases: Send + Sync {
    type Database: IndexDatabase;

    /// The database of this project. None when it cannot be opened, or was closed for good.
    fn open(&self, project_id: &str) -> Option<Self::Database>;
}

impl ProjectDatabases for Databases {
    type Database = DatabaseHandle;

    fn open(&self, project_id: &str) -> Option<DatabaseHandle> {
        self.project(project_id)
            .ok()
            .map(|connection| connection.handle())
    }
}

/// What this crate remembers of one connection.
#[derive(Debug, Default)]
pub(crate) struct ConnectionState {
    pub vec_capable: AtomicBool,
    pub vec_layout: Mutex<Option<VecLayout>>,
    pub budget: Mutex<Budget>,
    /// Held by the one whose turn to write comes next. Those after it get it in the order they asked.
    pub write_turn: tokio::sync::Mutex<()>,
    /// Held while a document is written with turns for others in between, see [`document_turn`]. It is held while its
    /// owner waits for its next turn, so it is a lock of `tokio`: who wants it waits without a thread.
    pub document_turn: Arc<tokio::sync::Mutex<()>>,
}

/// Waits until no document is half written, and keeps it so until the answer is dropped. For who writes a document in
/// turns, and for who removes one. None when the database was closed. The caller finds that out at its next use.
pub async fn document_turn(
    database: &impl IndexDatabase,
) -> Option<tokio::sync::OwnedMutexGuard<()>> {
    let state = database.with(|connection| Ok(state_of(connection))).ok()?;
    Some(Arc::clone(&state.document_turn).lock_owned().await)
}

/// The function `SQLite` keeps the number of the state in.
const NUMBER_FUNCTION: &str = "kangentic_search_index_state";

static NEXT_NUMBER: AtomicI64 = AtomicI64::new(1);
static STATES: Mutex<Option<HashMap<i64, Weak<ConnectionState>>>> = Mutex::new(None);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `SQLite` drops with the connection.
struct Kept {
    number: i64,
    _state: Arc<ConnectionState>,
}

impl Kept {
    /// A method, so that a closure which calls it holds all of this and not a copy of the number.
    const fn number(&self) -> i64 {
        self.number
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(states) = lock(&STATES).as_mut() {
            states.remove(&self.number);
        }
    }
}

/// The state of this connection, made the first time.
pub(crate) fn state_of(connection: &Connection) -> Arc<ConnectionState> {
    known_state(connection).unwrap_or_else(|| new_state(connection))
}

fn known_state(connection: &Connection) -> Option<Arc<ConnectionState>> {
    let mut statement = connection
        .prepare_cached("SELECT kangentic_search_index_state()")
        .ok()?;
    let number: i64 = statement.query_row([], |row| row.get(0)).ok()?;
    lock(&STATES).as_ref()?.get(&number)?.upgrade()
}

fn new_state(connection: &Connection) -> Arc<ConnectionState> {
    let state = Arc::new(ConnectionState::default());
    let number = NEXT_NUMBER.fetch_add(1, Ordering::Relaxed);
    lock(&STATES)
        .get_or_insert_default()
        .insert(number, Arc::downgrade(&state));
    let kept = Kept {
        number,
        _state: Arc::clone(&state),
    };
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY;
    // When SQLite has no memory left for it, the state lasts for this one use.
    if let Err(error) =
        connection.create_scalar_function(NUMBER_FUNCTION, 0, flags, move |_| Ok(kept.number()))
    {
        tracing::warn!("[retrieval] nothing is remembered of a connection: {error}");
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_keeps_its_state_and_takes_it_along() {
        let one = Connection::open_in_memory().unwrap();
        let two = Connection::open_in_memory().unwrap();
        state_of(&one).vec_capable.store(true, Ordering::Relaxed);
        assert!(state_of(&one).vec_capable.load(Ordering::Relaxed));
        assert!(!state_of(&two).vec_capable.load(Ordering::Relaxed));

        // Not lost in a transaction that is undone, nor with every statement SQLite kept.
        one.execute_batch("BEGIN; CREATE TABLE a (b); ROLLBACK")
            .unwrap();
        one.flush_prepared_statement_cache();
        assert!(state_of(&one).vec_capable.load(Ordering::Relaxed));

        let gone = Arc::downgrade(&state_of(&one));
        drop(one);
        assert!(gone.upgrade().is_none());
        assert!(
            !state_of(&Connection::open_in_memory().unwrap())
                .vec_capable
                .load(Ordering::Relaxed)
        );
    }
}
