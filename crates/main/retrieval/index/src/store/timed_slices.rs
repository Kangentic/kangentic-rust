//! Many small writes in a few short transactions, with a rest after each (`timed-slices.ts`).

use std::time::Instant;

use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::write_transaction;
use rusqlite::Connection;

use crate::store::CHUNKS_PER_TRANSACTION;
use crate::store::connection::{IndexDatabase, IndexError};
use crate::store::write_budget::{WorkClock, await_write_turn};

/// The most rows one transaction writes.
pub const SLICE_ROWS: usize = CHUNKS_PER_TRANSACTION;
/// The most text one transaction writes.
pub const SLICE_BYTES: usize = 64 * 1024;
/// How long one slice may be prepared for before it is written.
pub const PREPARE_BUDGET_MS: f64 = 25.0;

/// Writes one item, on the connection it was prepared with.
pub type WriteItem = Box<dyn FnOnce(&Connection) -> Result<(), IndexError> + Send>;

/// One item's write, ready to run.
pub struct PreparedWrite {
    pub rows: usize,
    pub bytes: usize,
    pub write: WriteItem,
}

/// The names a run of writes is timed under: `label` and `${label}:prepare` of the original.
#[derive(Debug, Clone, Copy)]
pub struct SliceLabel {
    pub write: &'static str,
    pub prepare: &'static str,
}

/// Runs the work, and tells the timer how long it took (`timeSyncWork`).
pub fn time_sync_work<T>(
    timer: &SyncWorkTimer,
    label: &'static str,
    work: impl FnOnce() -> T,
) -> T {
    let started_at = Instant::now();
    let result = work();
    timer(label, started_at.elapsed());
    result
}

fn over_cap(rows: usize, bytes: usize) -> bool {
    rows > SLICE_ROWS || bytes > SLICE_BYTES
}

/// Prepares and writes every item, a slice at a time. An item over a cap is written alone, outside a
/// transaction, because its write makes its own.
///
/// An item that cannot be prepared is left out. False when a write failed or `should_continue` said to stop,
/// and then the rest is not written.
pub async fn write_in_slices<Item>(
    database: &impl IndexDatabase,
    items: &[Item],
    prepare: impl Fn(&Connection, &Item) -> Result<Option<PreparedWrite>, IndexError>,
    label: SliceLabel,
    should_continue: impl Fn() -> bool,
    clock: &dyn WorkClock,
    timer: &SyncWorkTimer,
) -> bool {
    let mut waiting = items.iter();
    let mut carried: Option<PreparedWrite> = None;
    while waiting.len() > 0 || carried.is_some() {
        if !should_continue() {
            return false;
        }
        // The preparing and the write are one piece of work, as they are in the original.
        let written = database.with(|connection| {
            let mut slice = Slice::default();
            slice.extend(carried.take());
            carried = time_sync_work(timer, label.prepare, || {
                slice.fill(&mut waiting, clock, |item| {
                    prepare(connection, item).unwrap_or_else(|error| {
                        tracing::warn!(
                            "[retrieval] a {} item failed to prepare: {error}",
                            label.write
                        );
                        None
                    })
                })
            });
            if slice.writes.is_empty() {
                return Ok(());
            }
            time_sync_work(timer, label.write, || slice.write(connection))
        });
        if let Err(error) = written {
            tracing::warn!("[retrieval] a {} write failed: {error}", label.write);
            return false;
        }
        await_write_turn(database, clock).await;
    }
    should_continue()
}

#[derive(Default)]
struct Slice {
    writes: Vec<PreparedWrite>,
    rows: usize,
    bytes: usize,
}

impl Extend<PreparedWrite> for Slice {
    fn extend<Writes: IntoIterator<Item = PreparedWrite>>(&mut self, writes: Writes) {
        for prepared in writes {
            self.rows += prepared.rows;
            self.bytes += prepared.bytes;
            self.writes.push(prepared);
        }
    }
}

impl Slice {
    /// Takes items until a cap or the time is reached. The item that would pass a cap is returned, for the
    /// next slice.
    fn fill<'items, Item: 'items>(
        &mut self,
        waiting: &mut impl Iterator<Item = &'items Item>,
        clock: &dyn WorkClock,
        prepare: impl Fn(&Item) -> Option<PreparedWrite>,
    ) -> Option<PreparedWrite> {
        let preparing_since = clock.now();
        while !over_cap(self.rows, self.bytes) && clock.now() - preparing_since < PREPARE_BUDGET_MS
        {
            let Some(prepared) = prepare(waiting.next()?) else {
                continue;
            };
            let too_much = over_cap(self.rows + prepared.rows, self.bytes + prepared.bytes);
            if !self.writes.is_empty() && too_much {
                return Some(prepared);
            }
            self.extend([prepared]);
        }
        None
    }

    fn write(self, connection: &Connection) -> Result<(), IndexError> {
        let run = |connection: &Connection| {
            self.writes
                .into_iter()
                .try_for_each(|prepared| (prepared.write)(connection))
        };
        if over_cap(self.rows, self.bytes) {
            // More than one item never passes a cap.
            run(connection)
        } else {
            write_transaction(connection, run)
        }
    }
}
