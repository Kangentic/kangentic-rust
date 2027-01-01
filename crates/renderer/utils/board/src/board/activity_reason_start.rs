//! Since when each session does what it does now, so the board can say how long a tool has been running.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use kangentic_shared_types::ActivityReason;

/// A reason shows its time only once it has lasted this long.
pub const REASON_SETTLE_MS: i64 = 10_000;

/// What makes two reasons the same activity, or `None` for a reason that is not timed.
#[must_use]
pub fn reason_signature(reason: Option<&ActivityReason>) -> Option<String> {
    match reason? {
        ActivityReason::Tool { current_tool, .. } => Some(format!(
            "tool:{}",
            current_tool.as_deref().unwrap_or_default()
        )),
        ActivityReason::Subagent { .. } => Some("subagent".to_owned()),
        ActivityReason::BackgroundShell { .. } => Some("background-shell".to_owned()),
        ActivityReason::Idle { .. }
        | ActivityReason::Permission { .. }
        | ActivityReason::TurnActive => None,
    }
}

#[derive(Debug)]
struct ReasonStart {
    signature: String,
    started_at: i64,
}

/// When each session's activity began, by session.
#[derive(Debug, Default)]
pub struct ReasonStarts {
    by_session: RefCell<HashMap<String, ReasonStart>>,
}

impl ReasonStarts {
    /// Takes in the session's reason. The start stays while the activity is the same.
    pub fn note_reason_start(
        &self,
        session_id: &str,
        reason: Option<&ActivityReason>,
        now: i64,
    ) -> Option<i64> {
        let Some(signature) = reason_signature(reason) else {
            self.by_session.borrow_mut().remove(session_id);
            return None;
        };
        if let Some(started_at) = self.started_at(session_id, &signature) {
            return Some(started_at);
        }
        let start = ReasonStart {
            signature,
            started_at: now,
        };
        self.by_session
            .borrow_mut()
            .insert(session_id.to_owned(), start);
        Some(now)
    }

    /// The start that was noted for this reason, without noting anything.
    #[must_use]
    pub fn peek_reason_start(
        &self,
        session_id: &str,
        reason: Option<&ActivityReason>,
    ) -> Option<i64> {
        self.started_at(session_id, &reason_signature(reason)?)
    }

    fn started_at(&self, session_id: &str, signature: &str) -> Option<i64> {
        let starts = self.by_session.borrow();
        let start = starts.get(session_id)?;
        (start.signature == signature).then_some(start.started_at)
    }

    pub fn forget_reason_starts<'a>(&self, session_ids: impl IntoIterator<Item = &'a str>) {
        let mut starts = self.by_session.borrow_mut();
        for session_id in session_ids {
            starts.remove(session_id);
        }
    }

    pub fn reset(&self) {
        self.by_session.borrow_mut().clear();
    }
}

/// The starts that have settled, for one screen (`useSettledReasonStarts`).
///
/// When the start times on the screen change, it drops its timers, sets one for each of [`waits`], and calls
/// [`settle`] as each ends.
///
/// [`waits`]: SettledReasonStarts::waits
/// [`settle`]: SettledReasonStarts::settle
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettledReasonStarts {
    settled: HashSet<i64>,
}

impl SettledReasonStarts {
    /// Each different start time, earliest first, and how many milliseconds from now it settles.
    #[must_use]
    pub fn waits(start_times: &[i64], now: i64) -> Vec<(i64, i64)> {
        let different: BTreeSet<i64> = start_times.iter().copied().collect();
        different
            .into_iter()
            .map(|started_at| (started_at, (started_at + REASON_SETTLE_MS - now).max(0)))
            .collect()
    }

    /// Whether this one is new, which is when the screen draws again.
    pub fn settle(&mut self, started_at: i64) -> bool {
        self.settled.insert(started_at)
    }

    #[must_use]
    pub fn has(&self, started_at: i64) -> bool {
        self.settled.contains(&started_at)
    }
}
