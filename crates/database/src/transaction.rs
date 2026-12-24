//! Every transaction takes the write lock when it begins (`src/main/db/transaction.ts`).
//!
//! `SQLite` lets one connection write at a time. A plain `BEGIN` takes the lock at the first write,
//! and one that has read by then cannot wait for it: `SQLite` fails it at once with `SQLITE_BUSY`.
//! `BEGIN IMMEDIATE` takes the lock first, where the busy timeout applies, so the transaction waits.

use rusqlite::Connection;

/// Run `body` in a transaction that holds the write lock from its start. Inside another transaction
/// it is a savepoint, so only its own writes are undone when it fails.
///
/// An error from `body`, a failed commit and a panic all undo the writes.
///
/// # Errors
/// What `body` returned, or why `SQLite` could not begin or commit.
pub fn write_transaction<T, E>(
    connection: &Connection,
    body: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<T, E>
where
    E: From<rusqlite::Error>,
{
    // The savepoint has the name better-sqlite3 gives its own.
    let (begin, commit, undo) = if connection.is_autocommit() {
        ("BEGIN IMMEDIATE", "COMMIT", "ROLLBACK")
    } else {
        (
            "SAVEPOINT `\t_bs3.\t`",
            "RELEASE `\t_bs3.\t`",
            "ROLLBACK TO `\t_bs3.\t`; RELEASE `\t_bs3.\t`",
        )
    };
    connection.execute_batch(begin)?;
    let mut unfinished = Unfinished {
        connection,
        undo: Some(undo),
    };
    let result = body(connection)?;
    connection.execute_batch(commit)?;
    unfinished.undo = None;
    Ok(result)
}

/// A transaction that is undone when it goes out of scope, unless it was committed.
struct Unfinished<'connection> {
    connection: &'connection Connection,
    undo: Option<&'static str>,
}

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        // SQLite ends the whole transaction by itself on some errors, such as a full disk.
        if let Some(undo) = self.undo
            && !self.connection.is_autocommit()
        {
            // The error on its way to the caller says more than a failed rollback would.
            let _ = self.connection.execute_batch(undo);
        }
    }
}
