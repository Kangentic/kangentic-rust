//! `src/main/remote/live-spawn-refusal.ts`: a host refused to start an agent because another terminal of the
//! task is alive there, and this finds out what became of that one.

use std::collections::HashSet;
use std::time::Duration;

use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HelperSessionRecord, HelperSnapshot, SPAWN_REFUSED_LIVE_CODE,
};
use tokio::time::Instant;

use crate::error::{HostError, Result};

/// The longest a refused start waits for the other terminal, as the original's default.
pub const LIVE_REFUSAL_WAIT: Duration = Duration::from_millis(5000);
/// How long to wait before the host is asked again.
pub const LIVE_REFUSAL_POLL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveRefusalOutcome {
    /// Nothing else of the task was alive.
    Cleared,
    /// A terminal this app holds ended by itself.
    ClearedByWait,
    /// A terminal nothing here knows of was ended.
    EndedUnowned,
    /// A record still names the other terminal, so it waits to be taken back.
    PendingTakeBack,
    StillLive,
    HangupFailed,
    CouldNotAsk,
    /// The second try was refused as well.
    RetryRefused,
    RetrySkipped,
    /// Nothing looked.
    NotSettled,
}

impl LiveRefusalOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cleared => "cleared",
            Self::ClearedByWait => "cleared_by_wait",
            Self::EndedUnowned => "ended_unowned",
            Self::PendingTakeBack => "pending_take_back",
            Self::StillLive => "still_live",
            Self::HangupFailed => "hangup_failed",
            Self::CouldNotAsk => "could_not_ask",
            Self::RetryRefused => "retry_refused",
            Self::RetrySkipped => "retry_skipped",
            Self::NotSettled => "not_settled",
        }
    }

    /// `isClearedRefusal`: whether the start can be tried again.
    #[must_use]
    pub const fn is_cleared(self) -> bool {
        matches!(self, Self::Cleared | Self::ClearedByWait | Self::EndedUnowned)
    }
}

/// What was found, and after how long. [`HostError::live_refusal`] carries it on the start's error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRefusalSettlement {
    pub outcome: LiveRefusalOutcome,
    pub ran_for: Duration,
    /// The task's other terminals that were alive when the host last said. `None` when it never did.
    pub live_session_ids: Option<Vec<String>>,
}

impl LiveRefusalSettlement {
    /// `unsettledRefusal()`
    #[must_use]
    pub const fn unsettled() -> Self {
        Self {
            outcome: LiveRefusalOutcome::NotSettled,
            ran_for: Duration::ZERO,
            live_session_ids: None,
        }
    }
}

/// When to remove what a host keeps for another session of the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiblingHostRemoval {
    Now,
    AtExit,
    Keep,
}

impl SiblingHostRemoval {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Now => "now",
            Self::AtExit => "at_exit",
            Self::Keep => "keep",
        }
    }
}

/// `siblingHostRemoval`
#[must_use]
pub fn sibling_host_removal(
    sibling_id: &str,
    held_here: &HashSet<String>,
    live_session_ids: Option<&[String]>,
) -> SiblingHostRemoval {
    if held_here.contains(sibling_id) {
        return SiblingHostRemoval::AtExit;
    }
    match live_session_ids {
        Some(live) if !live.iter().any(|session_id| session_id == sibling_id) => SiblingHostRemoval::Now,
        _ => SiblingHostRemoval::Keep,
    }
}

#[must_use]
pub fn is_live_spawn_refusal(error: &HostError) -> bool {
    error.code() == Some(SPAWN_REFUSED_LIVE_CODE)
}

/// The start that was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRefusalInput {
    pub host_id: String,
    pub task_id: String,
    pub project_id: String,
    pub session_id: String,
}

/// The terminals of a host to end, as [`LiveRefusalHost::hang_up`] takes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HangUp {
    pub host_id: String,
    pub project_id: String,
    pub session_ids: HashSet<String>,
    pub keep_session_ids: HashSet<String>,
    pub wait: Duration,
}

/// `LiveSpawnRefusalDeps`: what is asked to settle a refusal.
pub trait LiveRefusalHost: Send + Sync {
    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>>;
    /// The sessions whose terminals this app holds on the host.
    fn held_here(&self, host_id: &str) -> HashSet<String>;
    /// The sessions the project's records say are running.
    ///
    /// # Errors
    /// When the records cannot be read.
    fn running_record_ids(&self, project_id: &str) -> Result<HashSet<String>>;
    /// Ends the terminals, and says how many there were.
    fn hang_up(&self, terminals: HangUp) -> Later<Result<usize>>;
}

/// `createLiveSpawnRefusalSettler(deps).settle(input)`, which takes no longer than `wait` and one more look.
pub async fn settle_live_refusal(
    host: &dyn LiveRefusalHost,
    input: &LiveRefusalInput,
    wait: Duration,
    poll: Duration,
) -> LiveRefusalSettlement {
    let started = Instant::now();
    let mut last_seen = None;
    let outcome = settle(host, input, started + wait, poll, &mut last_seen).await;
    LiveRefusalSettlement {
        outcome: outcome.unwrap_or_else(|stopped| stopped),
        ran_for: started.elapsed(),
        live_session_ids: last_seen,
    }
}

/// The task's other terminals that are alive.
async fn live_beside(
    host: &dyn LiveRefusalHost,
    input: &LiveRefusalInput,
    last_seen: &mut Option<Vec<String>>,
) -> std::result::Result<Vec<HelperSessionRecord>, LiveRefusalOutcome> {
    let snapshot = host.snapshot(&input.host_id).await;
    let mut records = snapshot.map_err(|_| LiveRefusalOutcome::CouldNotAsk)?.sessions;
    records.retain(|record| {
        record.alive
            && record.task_id.as_ref() == Some(&input.task_id)
            && record.session_id != input.session_id
    });
    *last_seen = Some(records.iter().map(|record| record.session_id.clone()).collect());
    Ok(records)
}

/// The outcome either way. An `Err` only leaves early.
async fn settle(
    host: &dyn LiveRefusalHost,
    input: &LiveRefusalInput,
    deadline: Instant,
    poll: Duration,
    last_seen: &mut Option<Vec<String>>,
) -> std::result::Result<LiveRefusalOutcome, LiveRefusalOutcome> {
    use LiveRefusalOutcome::{
        Cleared, ClearedByWait, CouldNotAsk, EndedUnowned, HangupFailed, PendingTakeBack, StillLive,
    };
    let live = live_beside(host, input, last_seen).await?;
    if live.is_empty() {
        return Ok(Cleared);
    }
    let held = host.held_here(&input.host_id);
    let live_count = live.len();
    let ids = live.into_iter().map(|record| record.session_id);
    let not_held: Vec<String> = ids.filter(|session_id| !held.contains(session_id)).collect();
    let has_unowned = !not_held.is_empty();
    if has_unowned {
        let running = host
            .running_record_ids(&input.project_id)
            .map_err(|_| CouldNotAsk)?;
        if not_held.iter().any(|session_id| running.contains(session_id)) {
            return Ok(PendingTakeBack);
        }
        let none_held = not_held.len() == live_count;
        let ended = host.hang_up(HangUp {
            host_id: input.host_id.clone(),
            project_id: input.project_id.clone(),
            session_ids: not_held.into_iter().collect(),
            keep_session_ids: running,
            wait: deadline.saturating_duration_since(Instant::now()),
        });
        ended.await.map_err(|_| HangupFailed)?;
        if none_held {
            *last_seen = Some(Vec::new());
            return Ok(EndedUnowned);
        }
    }
    loop {
        if live_beside(host, input, last_seen).await?.is_empty() {
            return Ok(if has_unowned { EndedUnowned } else { ClearedByWait });
        }
        if Instant::now() >= deadline {
            return Ok(StillLive);
        }
        tokio::time::sleep(poll).await;
    }
}

#[cfg(test)]
mod tests;
