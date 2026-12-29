//! Every transaction takes the write lock when it begins (`src/main/db/transaction.ts`).
//!
//! `SQLite` lets one connection write at a time. A plain `BEGIN` takes the lock at the first write,
//! and one that has read by then cannot wait for it. `SQLite` fails it at once with `SQLITE_BUSY`.
//! `BEGIN IMMEDIATE` takes the lock first, where the busy timeout applies, so the transaction waits.
//!
//! Three things can be told of a transaction. Each is set once for the whole process, as in the original,
//! because the repositories open their transactions themselves.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use rusqlite::Connection;

/// What runs after a commit: [`set_after_commit_hook`].
pub type AfterCommitHook = Arc<dyn Fn(&Connection) + Send + Sync>;

/// Who is told how long a transaction held the write lock: [`set_write_hold_observer`].
pub type WriteHoldObserver = Arc<dyn Fn(&Connection, Duration) + Send + Sync>;

/// Who is told the time of each part of a transaction: [`set_transaction_timer`].
pub type TransactionTimer = Arc<dyn Fn(TransactionSpan, Duration) + Send + Sync>;

/// A timed part of a transaction. The two mean different things: a long hold makes another process wait, and a
/// long wait means that this one did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionSpan {
    /// How long `BEGIN` waited for another connection. A wait below a millisecond is not told.
    LockWait,
    /// How long this connection held the lock, from the start of the body to the end of the commit.
    Transaction,
}

impl TransactionSpan {
    /// The name the original records it under.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::LockWait => "db:lock-wait",
            Self::Transaction => "db:transaction",
        }
    }
}

const SHORTEST_WAIT_TOLD: Duration = Duration::from_millis(1);

struct Watchers {
    after_commit: Option<AfterCommitHook>,
    write_hold: Option<WriteHoldObserver>,
    timer: Option<TransactionTimer>,
}

static WATCHERS: RwLock<Watchers> = RwLock::new(Watchers {
    after_commit: None,
    write_hold: None,
    timer: None,
});

fn set_watcher(set: impl FnOnce(&mut Watchers)) {
    set(&mut WATCHERS.write().unwrap_or_else(PoisonError::into_inner));
}

/// A copy, so that no lock is held while a watcher runs. It may write to the database itself.
fn watcher<T: Clone>(read: impl FnOnce(&Watchers) -> &Option<T>) -> Option<T> {
    read(&WATCHERS.read().unwrap_or_else(PoisonError::into_inner)).clone()
}

/// Set what runs after each outermost transaction committed and gave the write lock back, or None for nothing.
/// The search worker paces its checkpoints with it.
pub fn set_after_commit_hook(hook: Option<AfterCommitHook>) {
    set_watcher(|watchers| watchers.after_commit = hook);
}

/// Set who is told, after each outermost transaction committed, how long it held the write lock. The search
/// worker keeps its background writes to a share of the lock with it.
pub fn set_write_hold_observer(observer: Option<WriteHoldObserver>) {
    set_watcher(|watchers| watchers.write_hold = observer);
}

/// Set who is told the time of every transaction's parts, inner and failed ones included, while something
/// measures what holds a thread up (`isTimingSyncWork` and `recordSyncSpan` of the original).
pub fn set_transaction_timer(timer: Option<TransactionTimer>) {
    set_watcher(|watchers| watchers.timer = timer);
}

/// Run `body` in a transaction that holds the write lock from its start. Inside another transaction
/// it is a savepoint, so only its own writes are undone when it fails.
///
/// An error from `body`, a failed commit and a panic all undo the writes. A watcher that panics after the commit
/// changes nothing for the caller.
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
    // Asked before the body runs, which may change the watchers. The hook alone counts as it is after the commit.
    let timer = watcher(|watchers| &watchers.timer);
    let is_measured = timer.is_some() || watcher(|watchers| &watchers.write_hold).is_some();
    let asked_at = Instant::now();
    let mut locked_at = None;
    let result = run(connection, |connection| {
        locked_at = Some(Instant::now());
        body(connection)
    });
    let ended_at = Instant::now();
    // The lock was never taken when the body did not run.
    let locked_at = locked_at.unwrap_or(ended_at);
    let held = ended_at.duration_since(locked_at);

    if let Some(timer) = timer {
        let waited = locked_at.duration_since(asked_at);
        if waited >= SHORTEST_WAIT_TOLD {
            timer(TransactionSpan::LockWait, waited);
        }
        timer(TransactionSpan::Transaction, held);
    }
    // An inner transaction is a part of the outer one, which is told once.
    if result.is_ok() && connection.is_autocommit() {
        if is_measured && let Some(observer) = watcher(|watchers| &watchers.write_hold) {
            // The commit is done, so a panic of the observer must not make a failure of it.
            let _ = catch_unwind(AssertUnwindSafe(|| observer(connection, held)));
        }
        if let Some(hook) = watcher(|watchers| &watchers.after_commit) {
            // The commit is done, so a panic of the hook must not make a failure of it.
            let _ = catch_unwind(AssertUnwindSafe(|| hook(connection)));
        }
    }
    result
}

fn run<T, E>(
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
