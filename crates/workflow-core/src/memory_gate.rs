//! Lets one workflow agent at a time start a turn, and none while memory is low: `workflow-memory-gate.ts`.

use std::fmt;
use std::rc::Rc;

use kangentic_shared_types::{HostMemorySample, Number};

use crate::app::{HostMemory, MemoryHeadroom};

const MINUTE_MS: f64 = 60_000.0;
/// The least time between two starts.
pub const PACE_MS: f64 = MINUTE_MS;
/// How long a start holds up the next while its turn does not show.
pub const TURN_WAIT_MS: f64 = 3.0 * MINUTE_MS;
const SAMPLE_STALE_MS: f64 = 3.0 * MINUTE_MS;
const ABANDONED_AFTER_MS: f64 = 3.0 * MINUTE_MS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateHold {
    MemoryLow,
    Queued,
}

/// Whether a start may go now.
pub type GateDecision = Result<(), GateHold>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateMemoryReading {
    pub low: bool,
    /// `None` when there is no recent sample, or the system gives no number.
    pub free_bytes: Option<Number>,
}

struct Waiting {
    key: String,
    last_asked_at: f64,
}

struct InFlight {
    key: String,
    session_id: String,
    since: f64,
}

/// The line of starts. The app has one, and passes the time (`Date.now()`) with each call that reads it.
pub struct WorkflowMemoryGate {
    host: Rc<dyn HostMemory>,
    memory_is_low: bool,
    last_sample_at: Option<f64>,
    last_free_bytes: Option<Number>,
    waiting: Vec<Waiting>,
    in_flight: Option<InFlight>,
    last_release_at: Option<f64>,
}

impl fmt::Debug for WorkflowMemoryGate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkflowMemoryGate")
            .field("memory_is_low", &self.memory_is_low)
            .field("waiting", &self.waiting.len())
            .finish_non_exhaustive()
    }
}

impl WorkflowMemoryGate {
    #[must_use]
    pub fn new(host: Rc<dyn HostMemory>) -> Self {
        Self {
            host,
            memory_is_low: false,
            last_sample_at: None,
            last_free_bytes: None,
            waiting: Vec::new(),
            in_flight: None,
            last_release_at: None,
        }
    }

    pub fn on_sample(&mut self, sample: &HostMemorySample, now: f64) {
        let Some(headroom) = self.host.headroom(sample) else {
            return;
        };
        self.memory_is_low = self.host.is_low(headroom, self.memory_is_low);
        self.last_sample_at = Some(now);
        self.last_free_bytes = match headroom {
            MemoryHeadroom::Bytes { remaining_bytes, .. } => Some(remaining_bytes),
            MemoryHeadroom::Level { .. } => None,
        };
    }

    /// The last sample, unless it is too old to go by.
    #[must_use]
    pub fn reading(&self, now: f64) -> GateMemoryReading {
        let fresh = self.last_sample_at.is_some_and(|at| now - at <= SAMPLE_STALE_MS);
        GateMemoryReading {
            low: fresh && self.memory_is_low,
            free_bytes: self.last_free_bytes.filter(|_| fresh),
        }
    }

    /// Asks to start a turn of a session. The key keeps its place in the line until it may go, as long as it
    /// asks again within three minutes.
    ///
    /// # Errors
    /// What holds it.
    pub fn try_acquire(&mut self, key: &str, session_id: &str, now: f64) -> GateDecision {
        self.drop_abandoned(now);
        match self.waiting.iter_mut().find(|entry| entry.key == key) {
            Some(queued) => queued.last_asked_at = now,
            None => self.waiting.push(Waiting {
                key: key.to_owned(),
                last_asked_at: now,
            }),
        }
        if self.reading(now).low {
            return Err(GateHold::MemoryLow);
        }
        let continuing = self.is_in_flight(key);
        let other_starts = self
            .in_flight
            .as_ref()
            .is_some_and(|in_flight| now - in_flight.since < TURN_WAIT_MS && !continuing);
        let too_soon = self.last_release_at.is_some_and(|at| now - at < PACE_MS);
        let is_first = self.waiting.first().is_some_and(|entry| entry.key == key);
        if other_starts || too_soon || (!continuing && !is_first) {
            return Err(GateHold::Queued);
        }
        self.forget(key);
        self.in_flight = Some(InFlight {
            key: key.to_owned(),
            session_id: session_id.to_owned(),
            since: now,
        });
        self.last_release_at = Some(now);
        Ok(())
    }

    /// The turn of the session that was let go shows, so the next may go once the pace allows.
    pub fn note_thinking(&mut self, session_id: &str) {
        self.in_flight = self
            .in_flight
            .take()
            .filter(|in_flight| in_flight.session_id != session_id);
    }

    /// The key started nothing after all, so the next may go at once.
    pub fn release(&mut self, key: &str) {
        if self.is_in_flight(key) {
            self.in_flight = None;
            self.last_release_at = None;
        }
        self.forget(key);
    }

    /// The key leaves the line. The pace of its start stays.
    pub fn drop_key(&mut self, key: &str) {
        if self.is_in_flight(key) {
            self.in_flight = None;
        }
        self.forget(key);
    }

    fn is_in_flight(&self, key: &str) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|in_flight| in_flight.key == key)
    }

    fn forget(&mut self, key: &str) {
        self.waiting.retain(|entry| entry.key != key);
    }

    fn drop_abandoned(&mut self, now: f64) {
        self.waiting
            .retain(|entry| now - entry.last_asked_at <= ABANDONED_AFTER_MS);
        self.in_flight = self
            .in_flight
            .take()
            .filter(|in_flight| now - in_flight.since < TURN_WAIT_MS);
    }
}
