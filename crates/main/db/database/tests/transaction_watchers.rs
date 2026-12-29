//! What a transaction tells its watchers: the after-commit cases of
//! `tests/unit/transaction-helper.test.ts`, and the same for the lock observer and the timer. The watchers are
//! set for the whole process, so these tests are a program of their own and take turns. One test of the opening is
//! here too, because it asks the timer whether the open waited.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_database::{
    DatabaseError, OpenFailure, OpenStage, SystemStamps, TransactionSpan, open_project,
    set_after_commit_hook, set_transaction_timer, set_write_hold_observer, write_transaction,
};
use kangentic_run_guard::RunGuard;
use rusqlite::Connection;

static TURN: Mutex<()> = Mutex::new(());

/// What a watcher was told, and the time that came with it.
type Told = (String, Duration);

/// The shortest time a test asks for. None asks for a longest one, because the computer can be busy.
const LONG: Duration = Duration::from_millis(20);

/// Holds the turn, and takes every watcher out when the test ends.
struct Watching {
    _turn: MutexGuard<'static, ()>,
    told: Arc<Mutex<Vec<Told>>>,
}

impl Watching {
    fn new() -> Self {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let told = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&told);
        set_after_commit_hook(Some(Arc::new(move |connection| {
            let told = format!("hook, committed: {}", connection.is_autocommit());
            log.lock().unwrap().push((told, Duration::ZERO));
        })));
        let log = Arc::clone(&told);
        set_write_hold_observer(Some(Arc::new(move |connection, held| {
            let told = format!("hold, committed: {}", connection.is_autocommit());
            log.lock().unwrap().push((told, held));
        })));
        Self { _turn: turn, told }
    }

    fn time(&self) {
        let log = Arc::clone(&self.told);
        set_transaction_timer(Some(Arc::new(move |span: TransactionSpan, took| {
            log.lock().unwrap().push((span.name().to_owned(), took));
        })));
    }

    /// What was told since the last time. Each of `long` has to have come with a long time.
    fn told(&self, long: &[&str]) -> Vec<String> {
        let told = std::mem::take(&mut *self.told.lock().unwrap());
        for (name, took) in &told {
            assert!(
                !long.contains(&name.as_str()) || *took >= LONG,
                "{name}: {took:?}"
            );
        }
        told.into_iter().map(|(name, _)| name).collect()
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
        watching.told(&["hold, committed: true"]),
        ["hold, committed: true", "hook, committed: true"]
    );
}

#[test]
fn an_inner_transaction_is_told_only_to_the_timer() {
    let watching = Watching::new();
    watching.time();
    let connection = items();
    write_transaction(&connection, |connection| -> rusqlite::Result<()> {
        write_transaction(connection, add)?;
        assert_eq!(watching.told(&[]), ["db:transaction"]);
        std::thread::sleep(Duration::from_millis(25));
        Ok(())
    })
    .unwrap();
    assert_eq!(
        watching.told(&["db:transaction", "hold, committed: true"]),
        [
            "db:transaction",
            "hold, committed: true",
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
    assert_eq!(watching.told(&[]), ["db:transaction"]);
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
        watching.told(&["db:lock-wait"]),
        ["db:lock-wait", "db:transaction"]
    );
}

/// Opens a project whose tables another program changes meanwhile, and holds the lock for `hold`. `None` when the
/// open came so late that it did not wait for the lock.
fn opened_during(
    watching: &Watching,
    change: &str,
    hold: Duration,
) -> Option<Result<(), OpenFailure>> {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let open = || open_project(&guard, "board", None, &SystemStamps).map(drop);
    open().unwrap();
    let other = Connection::open(folder.path().join("projects").join("board.db")).unwrap();
    other
        .execute_batch("DROP INDEX idx_sessions_status; BEGIN IMMEDIATE")
        .unwrap();
    other.execute_batch(change).unwrap();
    watching.told(&[]);
    let opened = std::thread::scope(|scope| {
        let opener = scope.spawn(open);
        std::thread::sleep(hold);
        other.execute_batch("COMMIT").unwrap();
        opener.join().unwrap()
    });
    let told = std::mem::take(&mut *watching.told.lock().unwrap());
    let waited = |(name, took): &Told| name == "db:lock-wait" && *took >= LONG;
    told.iter().any(waited).then_some(opened)
}

/// Another program can change the tables after they were compared. The open waits for its lock, and then has to
/// compare them again. An open that waited had compared them before the change was there.
#[test]
fn tables_that_change_while_the_file_is_opened_are_compared_again() {
    let watching = Watching::new();
    watching.time();
    for (change, opens) in [
        ("CREATE INDEX idx_sessions_status ON sessions(status)", true),
        ("DROP TABLE task_issue_links", false),
    ] {
        // A busy computer opens late, so the lock is held longer until the open waits for it.
        let opened = [100, 400, 1_600, 3_200]
            .into_iter()
            .find_map(|hold| opened_during(&watching, change, Duration::from_millis(hold)));
        match opened.expect("an open that waited for the lock") {
            Ok(()) => assert!(opens, "{change}"),
            Err(failed) => {
                assert!(!opens, "{change}: {failed}");
                assert!(matches!(failed.error, DatabaseError::OtherTables { .. }));
                assert_eq!(failed.stage, OpenStage::Migrate);
            }
        }
    }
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
    assert!(watching.told(&[]).is_empty());
}

/// `keeps the committed result when the hook throws`, for the observer as well.
#[test]
fn a_watcher_that_panics_does_not_undo_a_commit() {
    let watching = Watching::new();
    set_write_hold_observer(Some(Arc::new(|_, _| panic!("the observer failed"))));
    let connection = items();
    assert_eq!(write_transaction(&connection, add).unwrap(), 1);
    assert_eq!(watching.told(&[]), ["hook, committed: true"]);
    set_after_commit_hook(Some(Arc::new(|_| panic!("the hook failed"))));
    assert_eq!(write_transaction(&connection, add).unwrap(), 1);
    assert!(connection.is_autocommit());
}

/// A timer or an observer that is set while a transaction runs starts with the next one. The hook counts at once.
#[test]
fn a_watcher_set_by_the_body_misses_that_transaction() {
    let watching = Watching::new();
    let observer = Arc::clone(&watching.told);
    set_write_hold_observer(None);
    let connection = items();
    write_transaction(&connection, |connection| {
        watching.time();
        let log = Arc::clone(&observer);
        set_write_hold_observer(Some(Arc::new(move |_, held| {
            log.lock().unwrap().push(("hold".to_owned(), held));
        })));
        add(connection)
    })
    .unwrap();
    assert_eq!(watching.told(&[]), ["hook, committed: true"]);
    write_transaction(&connection, add).unwrap();
    assert_eq!(
        watching.told(&[]),
        ["db:transaction", "hold", "hook, committed: true"]
    );
}
