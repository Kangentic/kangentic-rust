//! `turn-wait.ts`: waits until an agent finishes its turn.

use std::time::Duration;

use kangentic_agent_common::clock::Clock;
use kangentic_mcp_server::CancellationToken;
use kangentic_shared_domain::activity_engine::{ActivityDisposition, disposition_of};
use kangentic_shared_types::{ActivityState, ActivityStatsSnapshotRecentTransition};
use serde::Serialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep_until};

use crate::tools::agent_sessions::{AgentSessions, SessionChange};

/// The longest wait of one call, below the time after which an agent's client gives a call up.
pub const TURN_WAIT_MAX_TIMEOUT_MS: u32 = 45_000;
pub const TURN_WAIT_DEFAULT_TIMEOUT_MS: u32 = 30_000;
/// Not everything a wait looks at has an event.
const TURN_WAIT_POLL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnWaitOutcome {
    /// The turn ended.
    Idle,
    /// The agent waits for the owner.
    Permission,
    Exited,
    NotRunning,
    Timeout,
}

/// The agent that is waited on.
pub trait TurnTarget: Send + Sync {
    fn current_session(&self) -> Option<String>;
    /// The agent starts, or a message is on its way to it outside the messages of `pending_sends`.
    fn arriving(&self) -> bool;
    fn pending_sends(&self, session_id: &str) -> usize;
    /// When the last message to the session was entered.
    fn last_entered_at(&self, session_id: &str) -> Option<i64>;
}

#[derive(Debug, Clone)]
pub struct TurnWaitOptions {
    /// Only a turn that ends at this time or later counts, in milliseconds since 1970.
    pub since: f64,
    pub timeout: Duration,
    pub cancelled: CancellationToken,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnWaitResult {
    pub outcome: TurnWaitOutcome,
    pub state: Option<ActivityState>,
    pub session_id: Option<String>,
    /// In milliseconds since 1970.
    pub turn_ended_at: Option<f64>,
    pub turn_started: bool,
    pub pending_sends: usize,
    pub waited_ms: i64,
    pub is_aborted: bool,
}

/// The wait a call asked for, within bounds.
#[must_use]
pub fn clamp_turn_wait_timeout(requested: Option<f64>) -> Duration {
    let requested = requested.filter(|requested| requested.is_finite() && *requested > 0.0);
    let clamped = requested.map_or(TURN_WAIT_DEFAULT_TIMEOUT_MS, |requested| {
        (requested as u32).min(TURN_WAIT_MAX_TIMEOUT_MS)
    });
    Duration::from_millis(clamped.into())
}

/// When the newest change that counts and `matches` happened.
fn newest_since(
    transitions: &[ActivityStatsSnapshotRecentTransition],
    since: f64,
    matches: impl Fn(&ActivityStatsSnapshotRecentTransition) -> bool,
) -> Option<f64> {
    transitions
        .iter()
        .rev()
        .take_while(|change| change.ts.get() >= since)
        .find(|change| change.from != change.to && matches(change))
        .map(|change| change.ts.get())
}

fn turn_end_since(
    transitions: &[ActivityStatsSnapshotRecentTransition],
    since: f64,
) -> Option<f64> {
    newest_since(transitions, since, |change| {
        disposition_of(change.from) == ActivityDisposition::Active
            && disposition_of(change.to) == ActivityDisposition::Idle
    })
}

fn is_turn_started_since(
    transitions: &[ActivityStatsSnapshotRecentTransition],
    since: f64,
) -> bool {
    newest_since(transitions, since, |change| {
        disposition_of(change.to) == ActivityDisposition::Active
    })
    .is_some()
}

struct Wait<'a> {
    sessions: &'a dyn AgentSessions,
    target: &'a dyn TurnTarget,
    since: f64,
    seen: Option<String>,
    /// The event being looked at. The original looks while it is sent, so its state is the one that counts,
    /// also when the agent has gone on since.
    change: Option<SessionChange>,
}

impl Wait<'_> {
    /// A turn that ended before the last message was entered is not the one that message started.
    fn counts_from(&self, session_id: &str) -> f64 {
        let entered = self.target.last_entered_at(session_id);
        entered.map_or(self.since, |entered| self.since.max(entered as f64))
    }

    /// What the event being looked at says of the session.
    fn told_of(&self, session_id: &str) -> Option<ActivityState> {
        let change = self.change.as_ref();
        change
            .filter(|change| *change.session_id == *session_id)?
            .activity
    }

    fn state_of(&self, session_id: &str) -> Option<ActivityState> {
        self.told_of(session_id)
            .or_else(|| self.sessions.activity(session_id))
    }

    /// The changes of the session, without those that came after the event being looked at.
    fn transitions_of(&self, session_id: &str) -> Vec<ActivityStatsSnapshotRecentTransition> {
        let mut transitions = self.sessions.recent_transitions(session_id);
        let told = self.told_of(session_id);
        if let Some(last) = transitions
            .iter()
            .rposition(|change| Some(change.to) == told)
        {
            transitions.truncate(last + 1);
        }
        transitions
    }

    /// How the wait ends now, or `None` when it goes on.
    fn decide(&mut self) -> Option<TurnWaitOutcome> {
        let Some(session_id) = self.target.current_session() else {
            if self.target.arriving() {
                return None;
            }
            return Some(match self.seen {
                Some(_) => TurnWaitOutcome::Exited,
                None => TurnWaitOutcome::NotRunning,
            });
        };
        self.seen = Some(session_id.clone());
        let state = self.state_of(&session_id)?;
        if state == ActivityState::Permission {
            return Some(TurnWaitOutcome::Permission);
        }
        if disposition_of(state) == ActivityDisposition::Active {
            return None;
        }
        turn_end_since(
            &self.transitions_of(&session_id),
            self.counts_from(&session_id),
        )?;
        let is_more_coming = self.target.pending_sends(&session_id) > 0 || self.target.arriving();
        (!is_more_coming).then_some(TurnWaitOutcome::Idle)
    }

    fn concerns(&self, session_id: &str) -> bool {
        self.seen.as_deref() == Some(session_id)
            || self.target.current_session().as_deref() == Some(session_id)
    }

    fn result(self, outcome: TurnWaitOutcome, is_aborted: bool, waited_ms: i64) -> TurnWaitResult {
        let Some(live) = self.target.current_session() else {
            return TurnWaitResult {
                outcome,
                state: None,
                session_id: self.seen.filter(|_| outcome == TurnWaitOutcome::Exited),
                turn_ended_at: None,
                turn_started: false,
                pending_sends: 0,
                waited_ms,
                is_aborted,
            };
        };
        let state = self.state_of(&live);
        let transitions = self.transitions_of(&live);
        let counts_from = self.counts_from(&live);
        let is_active = state.map(disposition_of) == Some(ActivityDisposition::Active);
        TurnWaitResult {
            outcome,
            state,
            turn_ended_at: turn_end_since(&transitions, counts_from),
            turn_started: is_active || is_turn_started_since(&transitions, counts_from),
            pending_sends: self.target.pending_sends(&live),
            session_id: Some(live),
            waited_ms,
            is_aborted,
        }
    }
}

/// Waits until the agent's turn has ended, or something else ends the wait.
pub async fn wait_for_turn_end(
    sessions: &dyn AgentSessions,
    target: &dyn TurnTarget,
    clock: &dyn Clock,
    options: TurnWaitOptions,
) -> TurnWaitResult {
    let started_at = clock.now_ms();
    let mut wait = Wait {
        sessions,
        target,
        since: options.since,
        seen: None,
        change: None,
    };
    let (outcome, is_aborted) = wait_until_decided(&mut wait, &options).await;
    wait.result(outcome, is_aborted, clock.now_ms() - started_at)
}

/// How the wait ended, and whether the agent called it off.
async fn wait_until_decided(
    wait: &mut Wait<'_>,
    options: &TurnWaitOptions,
) -> (TurnWaitOutcome, bool) {
    if options.cancelled.is_cancelled() {
        return (TurnWaitOutcome::Timeout, true);
    }
    // From before the first look, so that no change falls in between.
    let mut changes = wait.sessions.changes();
    if let Some(outcome) = wait.decide() {
        return (outcome, false);
    }
    let start = Instant::now();
    let deadline = sleep_until(start + options.timeout);
    tokio::pin!(deadline);
    let mut poll = interval_at(start + TURN_WAIT_POLL, TURN_WAIT_POLL);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut has_changes = true;
    loop {
        wait.change = None;
        tokio::select! {
            biased;
            () = options.cancelled.cancelled() => return (TurnWaitOutcome::Timeout, true),
            () = &mut deadline => return (TurnWaitOutcome::Timeout, false),
            _ = poll.tick() => {}
            change = changes.recv(), if has_changes => match change {
                Ok(change) if !wait.concerns(&change.session_id) => continue,
                Ok(change) => wait.change = Some(change),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => has_changes = false,
            },
        }
        if let Some(outcome) = wait.decide() {
            return (outcome, false);
        }
    }
}
