//! Keeps the search worker's own writes to a share of the time (`write-budget.ts`).
//!
//! One connection writes at a time, so a long run of writes in the background would make the app wait for its
//! own. After each write the worker rests: four times as long as it held the lock, and nineteen times while
//! somebody else writes too.

use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_config::outside::Later;
use kangentic_database::set_write_hold_observer;
use rusqlite::Connection;

use crate::store::connection::{IndexDatabase, lock, state_of};
use crate::store::index_builds::QUIET_MS;

/// The share of the time the lock may be held while nobody else writes.
pub const IDLE_LOCK_DUTY: f64 = 0.2;
/// The share while somebody does.
pub const BUSY_LOCK_DUTY: f64 = 0.05;
/// The shortest time between two writes while somebody else writes.
pub const BUSY_COMMIT_GAP_MS: f64 = 50.0;

/// The time, and ways to let it pass. Times are in milliseconds from any one start.
pub trait WorkClock: Send + Sync {
    fn now(&self) -> f64;

    fn sleep(&self, ms: f64) -> Later<()>;

    /// Lets other work go first, without a wait.
    fn yield_turn(&self) -> Later<()>;
}

/// The computer's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemWorkClock;

impl WorkClock for SystemWorkClock {
    fn now(&self) -> f64 {
        static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);
        STARTED.elapsed().as_secs_f64() * 1000.0
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        // On Windows a timer of nothing takes a tick of 15.6 ms.
        if ms <= 0.0 {
            return self.yield_turn();
        }
        Box::pin(tokio::time::sleep(Duration::from_secs_f64(ms / 1000.0)))
    }

    fn yield_turn(&self) -> Later<()> {
        Box::pin(tokio::task::yield_now())
    }
}

/// What one connection wrote and saw others write.
#[derive(Debug)]
pub(crate) struct Budget {
    next_write_at: f64,
    /// `SQLite` counts this up when another connection commits.
    data_version: Option<i64>,
    foreign_commit_at: f64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            next_write_at: 0.0,
            data_version: None,
            foreign_commit_at: f64::NEG_INFINITY,
        }
    }
}

pub(crate) fn data_version(connection: &Connection) -> rusqlite::Result<i64> {
    connection
        .prepare_cached("PRAGMA data_version")?
        .query_row([], |row| row.get(0))
}

impl Budget {
    fn others_writing(&mut self, version: Option<i64>, now: f64) -> bool {
        if version.is_some() {
            if self.data_version.is_some() && self.data_version != version {
                self.foreign_commit_at = now;
            }
            self.data_version = version;
        }
        now - self.foreign_commit_at < QUIET_MS
    }

    fn record(&mut self, version: Option<i64>, held_ms: f64, now: f64) {
        let busy = self.others_writing(version, now);
        let duty = if busy { BUSY_LOCK_DUTY } else { IDLE_LOCK_DUTY };
        let rest = held_ms * (1.0 / duty - 1.0);
        let shortest = if busy { BUSY_COMMIT_GAP_MS } else { 0.0 };
        self.next_write_at = self.next_write_at.max(now) + rest.max(shortest);
    }
}

/// Counts a write that held the lock for this long.
pub fn record_write_hold(connection: &Connection, held_ms: f64, clock: &dyn WorkClock) {
    let now = clock.now();
    let version = data_version(connection).ok();
    lock(&state_of(connection).budget).record(version, held_ms, now);
}

/// Waits until this connection may write again. Those who wait for one connection go in the order they asked.
///
/// It returns at once when the database was closed. The caller finds that out at its next use.
pub async fn await_write_turn(database: &impl IndexDatabase, clock: &dyn WorkClock) {
    let Ok(state) = database.with(|connection| Ok(state_of(connection))) else {
        return;
    };
    // Kept through the wait, or the ones behind would all wake at the same time.
    let _turn = state.write_turn.lock().await;
    let wait_ms = lock(&state.budget).next_write_at - clock.now();
    if wait_ms > 0.0 {
        clock.sleep(wait_ms).await;
    } else {
        clock.yield_turn().await;
    }
}

/// Counts every write of this thread from here on, and tells `on_hold` how long each one held the lock, in
/// milliseconds. Only the search worker does this, and it writes on one thread.
pub fn install_write_budget(on_hold: Option<Arc<dyn Fn(f64) + Send + Sync>>) {
    let own_thread = thread::current().id();
    set_write_hold_observer(Some(Arc::new(move |connection, held| {
        if thread::current().id() != own_thread {
            return;
        }
        let held_ms = held.as_secs_f64() * 1000.0;
        record_write_hold(connection, held_ms, &SystemWorkClock);
        if let Some(on_hold) = &on_hold {
            on_hold(held_ms);
        }
    })));
}
