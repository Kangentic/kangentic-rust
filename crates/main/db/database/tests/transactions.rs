//! `write_transaction` on real connections: the cases of `tests/unit/transaction-helper.test.ts` that
//! are about the transaction itself.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use kangentic_database::{is_busy, sqlite_code, sqlite_message, write_transaction};
use rusqlite::Connection;
use tempfile::TempDir;

/// A file with one table, a connection that holds its write lock, and a second one that waits for
/// the lock as long as `timeout`.
fn locked_by_another(timeout: Duration) -> (TempDir, Connection, Connection) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("project.db");
    let holder = Connection::open(&file).unwrap();
    holder
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             INSERT INTO items (name) VALUES ('first');",
        )
        .unwrap();
    let waiting = Connection::open(&file).unwrap();
    waiting.busy_timeout(timeout).unwrap();
    holder
        .execute_batch("BEGIN IMMEDIATE; INSERT INTO items (name) VALUES ('held')")
        .unwrap();
    (folder, holder, waiting)
}

fn read_then_write(connection: &Connection) -> rusqlite::Result<()> {
    connection.query_row("SELECT COUNT(*) FROM items", [], |_| Ok(()))?;
    connection.execute("INSERT INTO items (name) VALUES ('second')", [])?;
    Ok(())
}

fn add(connection: &Connection, name: &str) -> rusqlite::Result<usize> {
    connection.execute("INSERT INTO items (name) VALUES (?1)", [name])
}

fn names(connection: &Connection) -> Vec<String> {
    connection
        .prepare("SELECT name FROM items ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn items() -> Connection {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .unwrap();
    connection
}

#[test]
fn a_plain_transaction_that_reads_first_fails_at_once() {
    let (_folder, _holder, waiting) = locked_by_another(Duration::from_secs(2));
    let started = Instant::now();
    waiting.execute_batch("BEGIN").unwrap();
    let error = read_then_write(&waiting).unwrap_err();
    assert!(is_busy(&error), "{error}");
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_write_transaction_waits_out_the_busy_timeout() {
    let (_folder, _holder, waiting) = locked_by_another(Duration::from_millis(150));
    let started = Instant::now();
    let error = write_transaction(&waiting, read_then_write).unwrap_err();
    assert!(started.elapsed() >= Duration::from_millis(140));
    assert!(is_busy(&error));
    assert_eq!(sqlite_message(&error), "database is locked");
    assert_eq!(sqlite_code(&error).as_deref(), Some("SQLITE_BUSY"));
    assert!(waiting.is_autocommit());
}

#[test]
fn a_write_transaction_commits_once_the_lock_is_free() {
    let (_folder, holder, waiting) = locked_by_another(Duration::from_millis(150));
    holder.execute_batch("COMMIT").unwrap();
    write_transaction(&waiting, read_then_write).unwrap();
    assert_eq!(names(&holder), ["first", "held", "second"]);
}

/// Reading first, then finding that another connection committed since, has a code of its own.
#[test]
fn a_stale_read_is_not_a_plain_lock_error() {
    let (_folder, holder, waiting) = locked_by_another(Duration::from_millis(50));
    waiting.execute_batch("BEGIN").unwrap();
    assert_eq!(names(&waiting), ["first"]);
    holder.execute_batch("COMMIT").unwrap();
    let error = add(&waiting, "second").unwrap_err();
    assert_eq!(sqlite_code(&error).as_deref(), Some("SQLITE_BUSY_SNAPSHOT"));
    assert!(!is_busy(&error));
}

#[test]
fn an_inner_failure_undoes_only_the_inner_writes() {
    let connection = items();
    write_transaction(&connection, |connection| {
        add(connection, "outer")?;
        let inner = write_transaction(connection, |connection| {
            add(connection, "inner")?;
            write_transaction(connection, |connection| add(connection, "innermost"))?;
            connection.execute("INSERT INTO items (name) VALUES (NULL)", [])
        });
        assert_eq!(
            sqlite_code(&inner.unwrap_err()).as_deref(),
            Some("SQLITE_CONSTRAINT_NOTNULL")
        );
        assert!(!connection.is_autocommit());
        write_transaction(connection, |connection| add(connection, "after"))
    })
    .unwrap();
    assert!(connection.is_autocommit());
    assert_eq!(names(&connection), ["outer", "after"]);
}

#[test]
fn a_failure_and_a_panic_undo_every_write() {
    let connection = items();
    let failed: Result<(), rusqlite::Error> = write_transaction(&connection, |connection| {
        write_transaction(connection, |connection| add(connection, "inner"))?;
        Err(rusqlite::Error::QueryReturnedNoRows)
    });
    assert!(failed.is_err());
    assert!(connection.is_autocommit());

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        write_transaction(&connection, |connection| -> rusqlite::Result<()> {
            add(connection, "lost")?;
            panic!("in the body")
        })
    }));
    assert!(panicked.is_err());
    assert!(connection.is_autocommit());
    assert_eq!(names(&connection), Vec::<String>::new());
}

#[test]
fn a_commit_that_fails_undoes_every_write() {
    let connection = items();
    connection
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE parts (item INTEGER REFERENCES items(id) DEFERRABLE INITIALLY DEFERRED);",
        )
        .unwrap();
    let error = write_transaction(&connection, |connection| {
        connection.execute("INSERT INTO parts VALUES (7)", [])
    })
    .unwrap_err();
    assert_eq!(
        sqlite_code(&error).as_deref(),
        Some("SQLITE_CONSTRAINT_FOREIGNKEY")
    );
    assert!(connection.is_autocommit());
    write_transaction(&connection, |connection| add(connection, "next")).unwrap();
    assert_eq!(names(&connection), ["next"]);
}

/// The app can be ended by force between two statements. The files as they are then are what the next start finds.
#[test]
fn an_end_between_two_writes_leaves_none_of_them() {
    let folder = tempfile::tempdir().unwrap();
    let (file, log) = (
        folder.path().join("project.db"),
        folder.path().join("project.db-wal"),
    );
    let connection = Connection::open(&file).unwrap();
    // So small a cache has SQLite write pages to the log before the commit.
    connection
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA cache_size = 1;
             CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             INSERT INTO items (name) VALUES ('first');",
        )
        .unwrap();
    let before = fs::read(&log).unwrap().len();
    let left = folder.path().join("left.db");
    write_transaction(&connection, |connection| {
        for _ in 0..200 {
            add(connection, &"x".repeat(1000))?;
        }
        assert!(fs::read(&log).unwrap().len() > before);
        fs::copy(&file, &left).unwrap();
        fs::copy(&log, folder.path().join("left.db-wal")).unwrap();
        Ok::<_, rusqlite::Error>(())
    })
    .unwrap();
    assert_eq!(names(&Connection::open(&left).unwrap()), ["first"]);
    assert_eq!(names(&connection).len(), 201);
}

/// `SQLite` answers a database that may not grow as it does a disk with no room.
#[test]
fn a_full_disk_undoes_every_write_and_the_next_one_works() {
    let connection = items();
    add(&connection, "first").unwrap();
    let limit = |pages: u32| {
        let sql = format!("PRAGMA max_page_count = {pages}");
        connection.query_row(&sql, [], |_| Ok(())).unwrap();
    };
    // The limit becomes the pages there are.
    limit(1);
    let error = write_transaction(&connection, |connection| {
        add(connection, "second")?;
        add(connection, &"x".repeat(100_000))
    })
    .unwrap_err();
    assert_eq!(sqlite_code(&error).as_deref(), Some("SQLITE_FULL"));
    assert!(connection.is_autocommit());
    assert_eq!(names(&connection), ["first"]);
    limit(1000);
    write_transaction(&connection, |connection| add(connection, "third")).unwrap();
    assert_eq!(names(&connection), ["first", "third"]);
}
