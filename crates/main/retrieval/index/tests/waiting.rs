//! Writes that wait for others: the cases of `tests/unit/write-budget.test.ts`, `timed-slices.test.ts` and
//! `index-builds-quiet.test.ts`, on a clock the test moves.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::cell::{Cell, RefCell};
use std::future::ready;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use common::{RecordedStamps, Shared, Timeline, no_timer};
use kangentic_config::outside::Later;
use kangentic_database::project_in_memory;
use kangentic_retrieval_index::connection::IndexError;
use kangentic_retrieval_index::index_builds::{
    QUIET_MS, QuietGateTiming, QuietWait, RETRIEVAL_INDEXES, build_missing_indexes_when_quiet,
    missing_retrieval_indexes, wait_for_quiet_database,
};
use kangentic_retrieval_index::timed_slices::{
    PREPARE_BUDGET_MS, PreparedWrite, SLICE_BYTES, SLICE_ROWS, SliceLabel, write_in_slices,
};
use kangentic_retrieval_index::write_budget::{
    BUSY_COMMIT_GAP_MS, BUSY_LOCK_DUTY, IDLE_LOCK_DUTY, WorkClock, await_write_turn,
    record_write_hold,
};
use rusqlite::Connection;
use tempfile::TempDir;

/// The worker's connection to a file, and the app's own, which commits when the test says so.
struct TwoWriters {
    worker: Arc<Shared>,
    app: Mutex<Connection>,
    _folder: TempDir,
}

fn two_writers() -> TwoWriters {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("project.db");
    let schema = project_in_memory(&RecordedStamps).unwrap();
    schema
        .execute("VACUUM INTO ?", [file.to_str().unwrap()])
        .unwrap();
    let open = || {
        let connection = Connection::open(&file).unwrap();
        connection
            .execute_batch("PRAGMA synchronous = OFF")
            .unwrap();
        connection
    };
    let worker = open();
    worker
        .query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .unwrap();
    let app = open();
    app.execute_batch("CREATE TABLE board (id INTEGER PRIMARY KEY)")
        .unwrap();
    TwoWriters {
        worker: Arc::new(Shared::new(worker)),
        app: Mutex::new(app),
        _folder: folder,
    }
}

impl TwoWriters {
    fn commit(&self) {
        let app = self.app.lock().unwrap();
        app.execute("INSERT INTO board DEFAULT VALUES", []).unwrap();
    }

    fn hold(&self, ms: f64, clock: &Timeline) {
        self.worker
            .on(|connection| record_write_hold(connection, ms, clock));
    }
}

/// Waits for the turn, and returns how long that took.
async fn turn_after(writers: &TwoWriters, clock: &Timeline) -> f64 {
    let before = clock.now();
    let woke = Arc::new(AtomicBool::new(false));
    let (worker, own_clock, done) = (
        Arc::clone(&writers.worker),
        clock.clone(),
        Arc::clone(&woke),
    );
    tokio::spawn(async move {
        await_write_turn(&*worker, &own_clock).await;
        done.store(true, Ordering::Relaxed);
    });
    clock.run(|| woke.load(Ordering::Relaxed)).await;
    assert!(woke.load(Ordering::Relaxed));
    clock.now() - before
}

fn assert_ms(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 0.005,
        "{actual} ms, expected {expected} ms"
    );
}

#[tokio::test]
async fn a_write_owes_four_times_its_hold_while_nobody_else_writes() {
    let (writers, clock) = (two_writers(), Timeline::default());
    assert_ms(turn_after(&writers, &clock).await, 0.0);
    writers.hold(4.0, &clock);
    assert_ms(
        turn_after(&writers, &clock).await,
        4.0 * (1.0 / IDLE_LOCK_DUTY - 1.0),
    );
}

#[tokio::test]
async fn a_write_owes_nineteen_times_its_hold_while_somebody_else_writes() {
    let (writers, clock) = (two_writers(), Timeline::default());
    writers.hold(4.0, &clock);
    writers.commit();
    clock.advance(16.0);
    writers.hold(4.0, &clock);
    let owed = 4.0 * (1.0 / BUSY_LOCK_DUTY - 1.0);
    assert_ms(turn_after(&writers, &clock).await, owed);

    writers.commit();
    writers.hold(0.5, &clock);
    assert_ms(turn_after(&writers, &clock).await, BUSY_COMMIT_GAP_MS);

    clock.advance(QUIET_MS + 500.0);
    writers.hold(4.0, &clock);
    assert_ms(
        turn_after(&writers, &clock).await,
        4.0 * (1.0 / IDLE_LOCK_DUTY - 1.0),
    );
}

/// Commits `count` times with a hold of `ms`, a turn before each.
fn writing_job(
    writers: &Arc<TwoWriters>,
    clock: &Timeline,
    ms: f64,
    count: u32,
    finished: &Arc<AtomicU32>,
) -> Arc<Mutex<Vec<f64>>> {
    let commits: Arc<Mutex<Vec<f64>>> = Arc::default();
    let (writers, clock, finished, log) = (
        Arc::clone(writers),
        clock.clone(),
        Arc::clone(finished),
        Arc::clone(&commits),
    );
    tokio::spawn(async move {
        for _ in 0..count {
            await_write_turn(&*writers.worker, &clock).await;
            log.lock().unwrap().push(clock.now());
            clock.advance(ms);
            writers.commit();
            writers.hold(ms, &clock);
        }
        finished.fetch_add(1, Ordering::Relaxed);
    });
    commits
}

#[tokio::test]
async fn two_jobs_share_one_budget() {
    let (writers, clock) = (Arc::new(two_writers()), Timeline::default());
    writers.hold(0.0, &clock);
    writers.commit();
    writers.hold(0.0, &clock);
    let (started_at, finished) = (clock.now(), Arc::new(AtomicU32::new(0)));
    let first = writing_job(&writers, &clock, 2.0, 60, &finished);
    let second = writing_job(&writers, &clock, 2.0, 60, &finished);
    clock.run(|| finished.load(Ordering::Relaxed) == 2).await;
    let commits = first.lock().unwrap().len() + second.lock().unwrap().len();
    assert_eq!((finished.load(Ordering::Relaxed), commits), (2, 120));
    let elapsed = clock.now() - started_at;
    assert!(240.0 / elapsed <= BUSY_LOCK_DUTY, "{elapsed} ms");
    assert!(120.0 / (elapsed / 1000.0) <= 1000.0 / BUSY_COMMIT_GAP_MS + 1.0);
}

#[tokio::test]
async fn turns_go_in_the_order_they_were_asked_for() {
    let (writers, clock) = (Arc::new(two_writers()), Timeline::default());
    writers.hold(0.0, &clock);
    writers.commit();
    writers.hold(0.0, &clock);
    let finished = Arc::new(AtomicU32::new(0));
    let looping = writing_job(&writers, &clock, 1.0, 1000, &finished);
    clock.run(|| looping.lock().unwrap().len() >= 10).await;
    let asked_at = clock.now();
    let one = writing_job(&writers, &clock, 1.0, 1, &finished);
    clock.run(|| !one.lock().unwrap().is_empty()).await;
    let waited = one.lock().unwrap()[0] - asked_at;
    assert!(waited <= 2.0 * BUSY_COMMIT_GAP_MS + 2.0, "{waited} ms");
}

#[tokio::test]
async fn a_closed_database_waits_for_no_turn() {
    let (writers, clock) = (two_writers(), Timeline::default());
    writers.hold(100.0, &clock);
    writers.worker.close();
    assert_ms(turn_after(&writers, &clock).await, 0.0);
}

const LABEL: SliceLabel = SliceLabel {
    write: "test",
    prepare: "test:prepare",
};

/// A clock that never moves by itself. It counts the rests.
#[derive(Default)]
struct StillClock {
    now: Mutex<f64>,
    rests: AtomicU32,
}

impl WorkClock for StillClock {
    fn now(&self) -> f64 {
        *self.now.lock().unwrap()
    }

    fn sleep(&self, _: f64) -> Later<()> {
        self.yield_turn()
    }

    fn yield_turn(&self) -> Later<()> {
        self.rests.fetch_add(1, Ordering::Relaxed);
        Box::pin(ready(()))
    }
}

struct Slices {
    finished: bool,
    /// The items of each transaction. One written outside of any is in brackets.
    transactions: Vec<String>,
    rests: u32,
}

/// Writes these items, each with this many rows and bytes, in at most `allowed` slices.
async fn slices(
    items: &[&str],
    size: impl Fn(&str) -> Result<Option<(usize, usize)>, IndexError>,
    prepare_ms: f64,
    allowed: u32,
) -> Slices {
    let database = Shared::project();
    let clock = StillClock::default();
    let written: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
    let prepare = |connection: &Connection, item: &&str| {
        assert!(connection.is_autocommit(), "prepared inside a transaction");
        *clock.now.lock().unwrap() += prepare_ms;
        let (item, log) = ((*item).to_owned(), Arc::clone(&written));
        Ok(size(&item)?.map(|(rows, bytes)| PreparedWrite {
            rows,
            bytes,
            write: Box::new(move |connection| {
                log.lock().unwrap().push((item, connection.is_autocommit()));
                Ok(())
            }),
        }))
    };
    let per_slice = RefCell::new(Vec::new());
    let left = Cell::new(allowed);
    let going = || {
        // Asked before every slice, so what was written since is one transaction.
        let slice: Vec<String> = written
            .lock()
            .unwrap()
            .drain(..)
            .map(|(item, alone)| if alone { format!("({item})") } else { item })
            .collect();
        if !slice.is_empty() {
            per_slice.borrow_mut().push(slice.join(" "));
        }
        let more = left.get() > 0;
        left.set(left.get().saturating_sub(1));
        more
    };
    let finished =
        write_in_slices(&database, items, prepare, LABEL, going, &clock, &no_timer()).await;
    Slices {
        finished,
        transactions: per_slice.into_inner(),
        rests: clock.rests.load(Ordering::Relaxed),
    }
}

#[tokio::test]
async fn small_writes_share_a_transaction_up_to_a_cap() {
    let few = slices(&["a", "b", "c", "d"], |_| Ok(Some((2, 100))), 0.0, 99).await;
    assert_eq!((few.finished, few.rests), (true, 1));
    assert_eq!(few.transactions, ["a b c d"]);

    let by_rows = |_: &str| Ok(Some((SLICE_ROWS / 3, 0)));
    let rows = slices(&["1", "2", "3", "4", "5", "6", "7"], by_rows, 0.0, 99).await;
    assert_eq!(rows.transactions, ["1 2 3", "4 5 6", "7"]);

    let by_bytes = |_: &str| Ok(Some((1, SLICE_BYTES / 2)));
    let bytes = slices(&["1", "2", "3", "4", "5"], by_bytes, 0.0, 99).await;
    assert_eq!(bytes.transactions, ["1 2", "3 4", "5"]);

    let one_large = |item: &str| Ok(Some((if item == "large" { SLICE_ROWS * 10 } else { 2 }, 0)));
    let large = slices(&["small", "large", "last"], one_large, 0.0, 99).await;
    assert_eq!(large.transactions, ["small", "(large)", "last"]);
}

#[tokio::test]
async fn a_slice_is_written_when_its_time_to_prepare_is_up() {
    let third = (PREPARE_BUDGET_MS / 3.0).ceil();
    let items = ["1", "2", "3", "4", "5", "6", "7"];
    let timed = slices(&items, |_| Ok(Some((1, 0))), third, 99).await;
    assert_eq!(timed.transactions, ["1 2 3", "4 5 6", "7"]);
    assert_eq!(timed.rests, 3);
}

#[tokio::test]
async fn an_item_that_cannot_be_prepared_is_left_out() {
    let size = |item: &str| match item {
        "bad" => Err(rusqlite::Error::InvalidQuery.into()),
        "skip" => Ok(None),
        _ => Ok(Some((1, 0))),
    };
    let some = slices(&["1", "bad", "skip", "4"], size, 0.0, 99).await;
    assert!(some.finished);
    assert_eq!(some.transactions, ["1 4"]);
}

#[tokio::test]
async fn a_run_stops_between_slices() {
    let one_each = |_: &str| Ok(Some((SLICE_ROWS, 0)));
    let stopped = slices(&["1", "2", "3"], one_each, 0.0, 1).await;
    assert!(!stopped.finished);
    assert_eq!(stopped.transactions, ["1"]);
}

#[tokio::test]
async fn a_failed_write_ends_the_run_and_undoes_its_slice() {
    let database = Shared::project();
    let clock = StillClock::default();
    let prepare = |_: &Connection, item: &i32| {
        let item = *item;
        Ok(Some(PreparedWrite {
            rows: 1,
            bytes: 0,
            write: Box::new(move |connection: &Connection| {
                connection.execute("INSERT INTO memory_meta VALUES (?, 'x')", [item])?;
                if item == 2 {
                    return Err(rusqlite::Error::InvalidQuery.into());
                }
                Ok(())
            }),
        }))
    };
    let finished = write_in_slices(
        &database,
        &[1, 2, 3],
        prepare,
        LABEL,
        || true,
        &clock,
        &no_timer(),
    )
    .await;
    assert!(!finished);
    let kept: i64 = database.on(|connection| {
        connection
            .query_row(
                "SELECT COUNT(*) FROM memory_meta WHERE value = 'x'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    });
    assert_eq!(kept, 0);
}

const TIMING: QuietGateTiming = QuietGateTiming {
    quiet_ms: 2_000.0,
    poll_ms: 250.0,
    cap_ms: 60_000.0,
};

/// A clock whose sleeps end at once, and during which the app commits at the times of a script.
struct ScriptedClock<Slept: Fn(f64) + Send + Sync> {
    now: Arc<Mutex<f64>>,
    slept: Slept,
}

impl<Slept: Fn(f64) + Send + Sync> WorkClock for ScriptedClock<Slept> {
    fn now(&self) -> f64 {
        *self.now.lock().unwrap()
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        let now = {
            let mut now = self.now.lock().unwrap();
            *now += ms;
            *now
        };
        (self.slept)(now);
        Box::pin(ready(()))
    }

    fn yield_turn(&self) -> Later<()> {
        Box::pin(ready(()))
    }
}

/// The app commits at these times.
fn scripted(writers: &TwoWriters, commits: &[f64]) -> impl WorkClock {
    let pending = Mutex::new(commits.to_vec());
    ScriptedClock {
        now: Arc::default(),
        slept: move |now| {
            let mut pending = pending.lock().unwrap();
            while pending.first().is_some_and(|at| *at <= now) {
                pending.remove(0);
                writers.commit();
            }
        },
    }
}

#[tokio::test]
async fn a_database_is_quiet_once_nobody_else_wrote_for_a_while() {
    let writers = two_writers();
    let clock = scripted(&writers, &[250.0, 750.0, 1500.0]);
    let waited = wait_for_quiet_database(&*writers.worker, &clock, || true, TIMING).await;
    assert_eq!(waited.unwrap(), QuietWait::Quiet);
    assert_ms(clock.now(), 3500.0);

    // The worker's own writes do not count.
    let clock = ScriptedClock {
        now: Arc::default(),
        slept: |now: f64| {
            writers.worker.on(|connection| {
                let sql = "INSERT INTO memory_meta (key, value) VALUES (?, 'x')";
                connection.execute(sql, [now.to_string()]).unwrap()
            });
        },
    };
    let waited = wait_for_quiet_database(&*writers.worker, &clock, || true, TIMING).await;
    assert_eq!(waited.unwrap(), QuietWait::Quiet);
    assert_ms(clock.now(), 2000.0);
}

#[tokio::test]
async fn the_wait_for_quiet_ends_at_its_cap_or_when_told() {
    let writers = two_writers();
    let every_second: Vec<f64> = (1..=70).map(|second| f64::from(second) * 1000.0).collect();
    let clock = scripted(&writers, &every_second);
    let waited = wait_for_quiet_database(&*writers.worker, &clock, || true, TIMING).await;
    assert_eq!(waited.unwrap(), QuietWait::Cap);
    assert_ms(clock.now(), 60_000.0);

    let clock = scripted(&writers, &[500.0, 1000.0, 1500.0]);
    let waited =
        wait_for_quiet_database(&*writers.worker, &clock, || clock.now() < 1200.0, TIMING).await;
    assert_eq!(waited.unwrap(), QuietWait::Stopped);

    // Closed while it slept: it must not read before it asks.
    let open = AtomicBool::new(true);
    let clock = ScriptedClock {
        now: Arc::default(),
        slept: |_| {
            open.store(false, Ordering::Relaxed);
            writers.worker.close();
        },
    };
    let going = || open.load(Ordering::Relaxed);
    let waited = wait_for_quiet_database(&*writers.worker, &clock, going, TIMING).await;
    assert_eq!(waited.unwrap(), QuietWait::Stopped);
}

#[tokio::test]
async fn every_missing_index_is_built_after_a_quiet_wait_of_its_own() {
    let writers = two_writers();
    let missing = |database: &Shared| {
        database.on(|connection| missing_retrieval_indexes(connection).unwrap())
    };

    let clock = scripted(&writers, &[]);
    let going = || clock.now() < 2100.0;
    let built =
        build_missing_indexes_when_quiet(&*writers.worker, &clock, going, TIMING, &no_timer())
            .await;
    assert_eq!(built.unwrap().len(), 1);
    assert_eq!(missing(&writers.worker), RETRIEVAL_INDEXES[1..]);

    let clock = scripted(&writers, &[100.0, 300.0]);
    let built =
        build_missing_indexes_when_quiet(&*writers.worker, &clock, || true, TIMING, &no_timer())
            .await
            .unwrap();
    let names: Vec<&str> = built.iter().map(|index| index.name).collect();
    assert_eq!(
        names,
        RETRIEVAL_INDEXES[1..]
            .iter()
            .map(|index| index.name)
            .collect::<Vec<_>>()
    );
    assert!(built.iter().all(|index| index.after == QuietWait::Quiet));
    assert_ms(clock.now(), 2500.0 + 2.0 * 2000.0);
    assert!(missing(&writers.worker).is_empty());

    let clock = scripted(&writers, &[]);
    let built =
        build_missing_indexes_when_quiet(&*writers.worker, &clock, || true, TIMING, &no_timer())
            .await;
    assert!(built.unwrap().is_empty());
}
