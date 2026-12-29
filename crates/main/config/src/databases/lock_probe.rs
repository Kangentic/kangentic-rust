//! Whether another connection holds a database's write lock (`write-lock-probe.ts`).
//!
//! The app asks before it leaves a slow search worker running, because a worker that stopped in the middle of a
//! write would hold up every write of the app. Such a worker cannot say so itself, so this asks `SQLite`.

use std::time::Duration;

use kangentic_database::is_busy;
use rusqlite::Connection;

use super::Databases;

/// Whether another connection holds the write lock. It never waits for it.
///
/// # Errors
/// What `SQLite` said, unless that was the lock.
pub fn write_lock_held_elsewhere(connection: &Connection) -> rusqlite::Result<bool> {
    // A transaction that is open here is this connection's own.
    if !connection.is_autocommit() {
        return Ok(false);
    }
    let timeout: u32 = connection.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
    connection.busy_timeout(Duration::ZERO)?;
    let held = match connection.execute_batch("BEGIN IMMEDIATE; ROLLBACK") {
        Ok(()) => Ok(false),
        Err(error) if is_busy(&error) => Ok(true),
        Err(error) => {
            // Left open, the transaction would hold the lock here, and every later answer would be "free".
            if !connection.is_autocommit() {
                // The error from before is the one that is told.
                let _ = connection.execute_batch("ROLLBACK");
            }
            Err(error)
        }
    };
    connection.busy_timeout(Duration::from_millis(timeout.into()))?;
    held
}

impl Databases {
    /// Whether another connection holds the write lock of a project database that is open here. A lock on one
    /// that is not open holds up nothing.
    ///
    /// # Errors
    /// What `SQLite` said of the first database that could not answer.
    pub fn another_connection_holds_write_lock(&self) -> rusqlite::Result<bool> {
        for project_id in self.open_project_ids() {
            if let Some(connection) = self.open_project(&project_id)
                && write_lock_held_elsewhere(&connection)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tempfile::TempDir;

    fn two_connections() -> (TempDir, Connection, Connection) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("project.db");
        let other = Connection::open(&file).unwrap();
        other
            .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE items (id INTEGER PRIMARY KEY)")
            .unwrap();
        let own = Connection::open(&file).unwrap();
        own.busy_timeout(Duration::from_secs(5)).unwrap();
        (folder, own, other)
    }

    fn timeout(connection: &Connection) -> i64 {
        connection
            .pragma_query_value(None, "busy_timeout", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn says_held_at_once_and_free_after_the_commit() {
        let (_folder, own, other) = two_connections();
        assert!(!write_lock_held_elsewhere(&own).unwrap());
        assert!(own.is_autocommit());
        other
            .execute_batch("BEGIN IMMEDIATE; INSERT INTO items DEFAULT VALUES")
            .unwrap();
        let started = Instant::now();
        assert!(write_lock_held_elsewhere(&own).unwrap());
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(timeout(&own), 5000);
        assert!(own.is_autocommit());
        other.execute_batch("COMMIT").unwrap();
        assert!(!write_lock_held_elsewhere(&own).unwrap());
        assert_eq!(timeout(&own), 5000);
        other
            .execute_batch("INSERT INTO items DEFAULT VALUES")
            .unwrap();
    }

    #[test]
    fn its_own_transaction_is_not_held_elsewhere() {
        let (_folder, own, _other) = two_connections();
        own.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(!write_lock_held_elsewhere(&own).unwrap());
        assert!(!own.is_autocommit());
    }

    #[test]
    fn a_failure_that_is_no_lock_is_passed_on_and_leaves_no_transaction() {
        let (_folder, mut own, other) = two_connections();
        // Refuses the rollback once, after the lock was taken.
        let mut refusals = 1;
        own.authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
            use rusqlite::hooks::{AuthAction, Authorization, TransactionOperation};
            if let AuthAction::Transaction {
                operation: TransactionOperation::Rollback,
            } = context.action
                && refusals > 0
            {
                refusals -= 1;
                return Authorization::Deny;
            }
            Authorization::Allow
        }))
        .unwrap();
        assert!(write_lock_held_elsewhere(&own).is_err());
        assert!(own.is_autocommit());
        assert_eq!(timeout(&own), 5000);
        other.execute_batch("BEGIN IMMEDIATE; ROLLBACK").unwrap();
    }
}
