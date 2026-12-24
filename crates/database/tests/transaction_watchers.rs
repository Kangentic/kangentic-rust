//! What a transaction tells its watchers: the after-commit cases of
//! `tests/unit/transaction-helper.test.ts`, and the same for the lock observer and the timer. The watchers are
//! set for the whole process, so these tests have a file of their own and take turns.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_database::{
    TransactionSpan, set_after_commit_hook, set_transaction_timer, set_write_hold_observer, write_transaction,
};
use rusqlite::Connection;

static TURN: Mutex<()> = Mutex::new(());

/// Holds the turn, and takes every watcher out when the test ends.
struct Watching {
    _turn: MutexGuard<'static, ()>,
    told: Arc<Mutex<Vec<String>>>,
}

impl Watching {
    fn new() -> Self {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let told = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&told);
        set_after_commit_hook(Some(Arc::new(move |connection| {
            log.lock()
                .unwrap()
                .push(format!("hook, committed: {}", connection.is_autocommit()));
        })));
        let log = Arc::clone(&told);
        set_write_hold_observer(Some(Arc::new(move |connection, held| {
            let long = held >= Duration::from_millis(20);
            log.lock().unwrap().push(format!(
                "hold, committed: {}, long: {long}",
                connection.is_autocommit()
            ));
        })));
        Self { _turn: turn, told }
    }

    fn time(&self) {
        let log = Arc::clone(&self.told);
        set_transaction_timer(Some(Arc::new(move |span: TransactionSpan, took| {
            let long = took >= Duration::from_millis(20);
            log.lock().unwrap().push(format!("{}, long: {long}", span.name()));
        })));
    }

    fn told(&self) -> Vec<String> {
        std::mem::take(&mut *self.told.lock().unwrap())
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        set_after_commit_hook(None);
        set_write_hold_observer(None);
        set_transaction_timer(None);
    }
}

fn items() -> Connection {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .unwrap();
    connection
}

fn add(connection: &Connection) -> rusqlite::Result<usize> {
    connection.execute("INSERT INTO items (name) VALUES ('one')", [])
}

#[test]
fn a_commit_is_told_once_and_after_it_is_done() {
    let watching = Watching::new();
    let connection = items();
    let answer = write_transaction(&connection, |connection| {
        std::thread::sleep(Duration::from_millis(25));
        add(connection)
    });
    assert_eq!(answer.unwrap(), 1);
    assert_eq!(
        watching.told(),
        ["hold, committed: true, long: true", "hook, committed: true"]
    );
}

#[test]
fn an_inner_transaction_is_told_only_to_the_timer() {
    let watching = Watching::new();
    watching.time();
    let connection = items();
    write_transaction(&connection, |connection| -> rusqlite::Result<()> {
        write_transaction(connection, add)?;
        assert_eq!(watching.told(), ["db:transaction, long: false"]);
        std::thread::sleep(Duration::from_millis(25));
        Ok(())
    })
    .unwrap();
    assert_eq!(
        watching.told(),
        [
            "db:transaction, long: true",
            "hold, committed: true, long: true",
            "hook, committed: true"
        ]
    );
}

#[test]
fn a_transaction_that_is_undone_is_told_only_to_the_timer() {
    let watching = Watching::new();
    watching.time();
    let connection = items();
    let failed: rusqlite::Result<()> = write_transaction(&connection, |connection| {
        add(connection)?;
        Err(rusqlite::Error::QueryReturnedNoRows)
    });
    assert!(failed.is_err());
    assert_eq!(watching.told(), ["db:transaction, long: false"]);
}

#[test]
fn a_wait_for_the_lock_is_not_a_hold() {
    let watching = Watching::new();
    watching.time();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("project.db");
    let holder = Connection::open(&file).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let waiting = Connection::open(&file).unwrap();
    waiting.busy_timeout(Duration::from_millis(60)).unwrap();
    assert!(write_transaction(&waiting, add).is_err());
    assert_eq!(
        watching.told(),
        ["db:lock-wait, long: true", "db:transaction, long: false"]
    );
}

/// The search worker's hook writes too, so none may run while a lock on the watchers is held.
#[test]
fn a_hook_can_write_and_set_a_watcher() {
    let watching = Watching::new();
    set_write_hold_observer(None);
    set_after_commit_hook(Some(Arc::new(|connection| {
        set_after_commit_hook(None);
        write_transaction(connection, add).unwrap();
    })));
    let connection = items();
    write_transaction(&connection, add).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2);
    assert!(watching.told().is_empty());
}
