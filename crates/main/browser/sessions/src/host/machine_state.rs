//! Two facts about the computer that a report of a lost screenshot names: how far the system slowed the
//! processor down, and how long ago the computer woke up.

use std::sync::{Mutex, PoisonError};

use kangentic_browser_cdp::CpuSpeedLimit;
use serde::Serialize;

/// The latest speed limit the system put on the processor.
#[derive(Debug, Default)]
pub struct CpuSpeedLimits {
    latest: Mutex<Option<f64>>,
}

impl CpuSpeedLimits {
    /// `None`, or a number that is not finite, makes it unknown again.
    pub fn note(&self, limit: Option<f64>) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) =
            limit.filter(|limit| limit.is_finite());
    }

    #[must_use]
    pub fn bucket(&self) -> CpuSpeedLimit {
        match *self.latest.lock().unwrap_or_else(PoisonError::into_inner) {
            None => CpuSpeedLimit::Unknown,
            Some(limit) if limit >= 100.0 => CpuSpeedLimit::None,
            Some(limit) if limit >= 75.0 => CpuSpeedLimit::From75To99,
            Some(limit) if limit >= 50.0 => CpuSpeedLimit::From50To74,
            Some(_) => CpuSpeedLimit::Under50,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SinceWake {
    /// It has not woken since the app started.
    None,
    #[serde(rename = "under_30s")]
    Under30Seconds,
    #[serde(rename = "under_2m")]
    Under2Minutes,
    #[serde(rename = "under_10m")]
    Under10Minutes,
    #[serde(rename = "over_10m")]
    Over10Minutes,
}

impl SinceWake {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Under30Seconds => "under_30s",
            Self::Under2Minutes => "under_2m",
            Self::Under10Minutes => "under_10m",
            Self::Over10Minutes => "over_10m",
        }
    }
}

/// When the computer last woke up. Times are milliseconds since 1970.
#[derive(Debug, Default)]
pub struct WakeClock {
    last_wake_at: Mutex<Option<i64>>,
}

impl WakeClock {
    pub fn note_wake(&self, now: i64) {
        *self
            .last_wake_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(now);
    }

    #[must_use]
    pub fn since_wake(&self, now: i64) -> SinceWake {
        let last_wake_at = *self
            .last_wake_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(last_wake_at) = last_wake_at else {
            return SinceWake::None;
        };
        match now - last_wake_at {
            ..30_000 => SinceWake::Under30Seconds,
            30_000..120_000 => SinceWake::Under2Minutes,
            120_000..600_000 => SinceWake::Under10Minutes,
            _ => SinceWake::Over10Minutes,
        }
    }
}
