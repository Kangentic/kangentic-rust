//! When to hold a terminal's program up, because nobody is keeping up with what it writes.
//!
//! Two backlogs count: what was sent to a window and not yet acknowledged, and what still waits to be
//! sent. The program is paused when either passes its high mark, and resumed once both are low.

use indexmap::IndexMap;

/// Unacknowledged output that pauses the program.
pub const BACKPRESSURE_HIGH_WATER: usize = 1024 * 1024;
/// Unacknowledged output at which it may go on.
pub const BACKPRESSURE_LOW_WATER: usize = 256 * 1024;
/// Output waiting to be sent that pauses the program.
pub const PENDING_HIGH_WATER: usize = 4 * 1024 * 1024;
/// Waiting output at which it may go on.
pub const PENDING_LOW_WATER: usize = 256 * 1024;
/// How long a pause may go without an acknowledgement before it is let go.
pub const STALE_PAUSE_MS: i64 = 10_000;
/// How often to look for such a pause.
pub const STALE_PAUSE_CHECK_MS: u64 = 1_000;
/// The high mark of a session whose window stopped answering, until it answers again.
pub const RELEASED_HIGH_WATER: usize = 8 * BACKPRESSURE_HIGH_WATER;

/// The programs a [`BackpressureController`] holds up, by session.
pub trait PauseResume {
    /// Stops reading the session's terminal. False when it has none, or when the pause failed. The
    /// session then does not count as paused, and the next output tries again.
    fn pause(&mut self, session_id: &str) -> bool;

    /// Reads the session's terminal again. A session with no terminal, or a resume that fails, changes
    /// nothing.
    fn resume(&mut self, session_id: &str);
}

/// The marks a [`BackpressureController`] works with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackpressureLimits {
    pub high_water: usize,
    pub low_water: usize,
    pub pending_high_water: usize,
    pub pending_low_water: usize,
    pub stale_pause_ms: i64,
    pub released_high_water: usize,
}

impl Default for BackpressureLimits {
    fn default() -> Self {
        Self {
            high_water: BACKPRESSURE_HIGH_WATER,
            low_water: BACKPRESSURE_LOW_WATER,
            pending_high_water: PENDING_HIGH_WATER,
            pending_low_water: PENDING_LOW_WATER,
            stale_pause_ms: STALE_PAUSE_MS,
            released_high_water: RELEASED_HIGH_WATER,
        }
    }
}

/// A pause [`BackpressureController::release_stale_pauses`] let go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StalePauseRelease {
    pub session_id: String,
    pub in_flight: usize,
    pub idle_ms: i64,
}

#[derive(Debug)]
struct Backlog {
    in_flight: usize,
    pending: usize,
    paused: bool,
    last_progress_at_ms: i64,
    /// Let go while its window did not answer, so the higher mark counts until it does.
    released: bool,
}

/// Counts each session's backlog, in UTF-16 units, and pauses and resumes its program.
#[derive(Debug)]
pub struct BackpressureController<P> {
    programs: P,
    limits: BackpressureLimits,
    /// In the order the sessions first wrote, which is the order releases are reported in.
    sessions: IndexMap<String, Backlog>,
}

impl<P: PauseResume> BackpressureController<P> {
    pub fn new(programs: P, limits: BackpressureLimits) -> Self {
        Self {
            programs,
            limits,
            sessions: IndexMap::new(),
        }
    }

    /// The programs this controller was given.
    pub const fn programs_mut(&mut self) -> &mut P {
        &mut self.programs
    }

    /// `amount` was sent to the session's window.
    pub fn record_emitted(&mut self, session_id: &str, amount: usize, now_ms: i64) {
        if amount == 0 {
            return;
        }
        let backlog = Self::backlog_for(&mut self.sessions, session_id, now_ms);
        backlog.in_flight += amount;
        Self::pause_if_behind(
            &mut self.programs,
            &self.limits,
            session_id,
            backlog,
            now_ms,
        );
    }

    /// The session's window has taken `amount`.
    pub fn acknowledge(&mut self, session_id: &str, amount: usize, now_ms: i64) {
        let Some(backlog) = self.sessions.get_mut(session_id) else {
            return;
        };
        backlog.last_progress_at_ms = now_ms;
        backlog.released = false;
        backlog.in_flight = backlog.in_flight.saturating_sub(amount);
        Self::resume_if_caught_up(&mut self.programs, &self.limits, session_id, backlog);
    }

    /// Forgets what a window that stopped answering still owes, so its program goes on. A program that
    /// is paused for output still waiting to be sent stays paused until that is sent.
    pub fn release_stale_pauses(&mut self, now_ms: i64) -> Vec<StalePauseRelease> {
        let mut released = Vec::new();
        for (session_id, backlog) in &mut self.sessions {
            if !backlog.paused || backlog.in_flight <= self.limits.low_water {
                continue;
            }
            let idle_ms = now_ms - backlog.last_progress_at_ms;
            if idle_ms < self.limits.stale_pause_ms {
                continue;
            }
            released.push(StalePauseRelease {
                session_id: session_id.clone(),
                in_flight: backlog.in_flight,
                idle_ms,
            });
            backlog.in_flight = 0;
            backlog.released = true;
            Self::resume_if_caught_up(&mut self.programs, &self.limits, session_id, backlog);
        }
        released
    }

    /// Whether any session is paused, which is when a stale pause is possible.
    #[must_use]
    pub fn has_paused_session(&self) -> bool {
        self.sessions.values().any(|backlog| backlog.paused)
    }

    /// `amount` now waits to be sent to the session's window.
    pub fn record_pending(&mut self, session_id: &str, amount: usize, now_ms: i64) {
        // Nothing to resume and nothing worth pausing for: keep no entry.
        if amount < self.limits.pending_high_water && !self.sessions.contains_key(session_id) {
            return;
        }
        let backlog = Self::backlog_for(&mut self.sessions, session_id, now_ms);
        backlog.pending = amount;
        Self::pause_if_behind(
            &mut self.programs,
            &self.limits,
            session_id,
            backlog,
            now_ms,
        );
        Self::resume_if_caught_up(&mut self.programs, &self.limits, session_id, backlog);
    }

    /// Resumes the session if it is paused, and forgets its backlog.
    pub fn release(&mut self, session_id: &str) {
        let Some(backlog) = self.sessions.shift_remove(session_id) else {
            return;
        };
        if backlog.paused {
            self.programs.resume(session_id);
        }
    }

    /// Resumes every paused session, and forgets every backlog.
    pub fn reset(&mut self) {
        for (session_id, backlog) in self.sessions.drain(..) {
            if backlog.paused {
                self.programs.resume(&session_id);
            }
        }
    }

    #[must_use]
    pub fn is_paused(&self, session_id: &str) -> bool {
        self.sessions
            .get(session_id)
            .is_some_and(|backlog| backlog.paused)
    }

    /// What was sent to the session's window and not yet acknowledged.
    #[must_use]
    pub fn in_flight(&self, session_id: &str) -> usize {
        self.sessions
            .get(session_id)
            .map_or(0, |backlog| backlog.in_flight)
    }

    fn backlog_for<'a>(
        sessions: &'a mut IndexMap<String, Backlog>,
        session_id: &str,
        now_ms: i64,
    ) -> &'a mut Backlog {
        sessions
            .entry(session_id.to_owned())
            .or_insert_with(|| Backlog {
                in_flight: 0,
                pending: 0,
                paused: false,
                last_progress_at_ms: now_ms,
                released: false,
            })
    }

    fn pause_if_behind(
        programs: &mut P,
        limits: &BackpressureLimits,
        session_id: &str,
        backlog: &mut Backlog,
        now_ms: i64,
    ) {
        let high_water = if backlog.released {
            limits.released_high_water
        } else {
            limits.high_water
        };
        let is_behind =
            backlog.in_flight >= high_water || backlog.pending >= limits.pending_high_water;
        if !backlog.paused && is_behind && programs.pause(session_id) {
            backlog.paused = true;
            backlog.last_progress_at_ms = now_ms;
        }
    }

    fn resume_if_caught_up(
        programs: &mut P,
        limits: &BackpressureLimits,
        session_id: &str,
        backlog: &mut Backlog,
    ) {
        let is_behind =
            backlog.in_flight > limits.low_water || backlog.pending > limits.pending_low_water;
        if backlog.paused && !is_behind {
            programs.resume(session_id);
            // Also when there was no terminal to resume: its session is on its way out.
            backlog.paused = false;
        }
    }
}
