//! Who held the database for writing when a write of the app had to wait until it gave up.
//!
//! The search worker tells how long each of its own holds took. A report of a busy database then says how
//! long the longest one near it was.

use std::collections::VecDeque;
use std::sync::Mutex;

use indexmap::IndexMap;

use crate::lock;

/// How far back a hold still explains a busy database.
pub const SQLITE_BUSY_LOOKBACK_MS: i64 = 30_000;
/// How long a report of a busy database waits, so the worker's holds arrive first.
pub const SQLITE_BUSY_REPORT_DELAY_MS: u64 = 10_000;
const MAX_KEPT_HOLDS: usize = 64;

/// Whether the terminals' process held the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtyHostHeld {
    Yes,
    No,
    Unknown,
}

impl PtyHostHeld {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
    }
}

struct PostedHold {
    at: i64,
    held_ms: f64,
}

/// The last holds the search worker told of.
#[derive(Default)]
pub struct RetrievalWriteHolds {
    posted: Mutex<VecDeque<PostedHold>>,
}

impl RetrievalWriteHolds {
    /// Notes one hold that ended at `now`. A time that is no real length of time is left out.
    pub fn record(&self, held_ms: f64, now: i64) {
        if !held_ms.is_finite() || held_ms < 0.0 {
            return;
        }
        let mut posted = lock(&self.posted);
        posted.push_back(PostedHold { at: now, held_ms });
        while posted.len() > MAX_KEPT_HOLDS {
            posted.pop_front();
        }
    }

    /// The longest hold told of in the last `window_ms`, in milliseconds.
    #[must_use]
    pub fn longest_within(&self, window_ms: i64, now: i64) -> Option<f64> {
        lock(&self.posted)
            .iter()
            .filter(|hold| now - hold.at <= window_ms)
            .map(|hold| hold.held_ms)
            .reduce(f64::max)
    }

    pub fn reset(&self) {
        lock(&self.posted).clear();
    }

    /// The tags of a report of a busy database.
    #[must_use]
    pub fn busy_context(&self, pty_host_held: PtyHostHeld, now: i64) -> IndexMap<String, String> {
        let longest = self.longest_within(SQLITE_BUSY_LOOKBACK_MS, now);
        IndexMap::from([
            (
                "retrieval_longest_hold".to_owned(),
                bucket_write_hold(longest).to_owned(),
            ),
            (
                "pty_host_held".to_owned(),
                pty_host_held.as_str().to_owned(),
            ),
        ])
    }
}

/// A length of time as one of a few fixed words.
#[must_use]
pub fn bucket_write_hold(held_ms: Option<f64>) -> &'static str {
    match held_ms {
        None => "none",
        Some(held) if held < 1_000.0 => "<1s",
        Some(held) if held < 5_000.0 => "1-5s",
        Some(held) if held < 10_000.0 => "5-10s",
        Some(held) if held < 30_000.0 => "10-30s",
        Some(_) => "30s+",
    }
}
