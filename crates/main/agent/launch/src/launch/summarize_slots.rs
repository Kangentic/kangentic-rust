//! How many times an hour the app asks an agent for a name or a summary.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

const ONE_HOUR_MS: i64 = 60 * 60 * 1000;

/// The calls of the last hour. The app has one, shared by everything that asks.
#[derive(Debug, Default)]
pub struct SummarizeSlots(Mutex<VecDeque<i64>>);

impl SummarizeSlots {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether another call may start now, which also counts it. A limit of 0 or less is no limit.
    pub fn try_acquire(&self, limit_per_hour: f64, now_ms: i64) -> bool {
        if limit_per_hour <= 0.0 {
            return true;
        }
        let mut calls = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let cutoff = now_ms - ONE_HOUR_MS;
        while calls.front().is_some_and(|call| *call < cutoff) {
            calls.pop_front();
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "nobody makes 2^53 calls an hour"
        )]
        if calls.len() as f64 >= limit_per_hour {
            return false;
        }
        calls.push_back(now_ms);
        true
    }
}
