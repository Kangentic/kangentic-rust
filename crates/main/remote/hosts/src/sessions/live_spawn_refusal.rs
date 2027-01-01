//! `src/main/remote/live-spawn-refusal.ts`: a host refused to start an agent because another terminal of the
//! task is alive there, and this finds out what became of that one.

use std::collections::HashSet;
use std::time::Duration;

use kangentic_pty_lifecycle::remote_sessions::{LiveRefusalInput, SiblingHostRemoval};
use kangentic_pty_lifecycle::spawn::start_error::{LiveRefusal, LiveRefusalOutcome};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{HelperSessionRecord, HelperSnapshot};
use tokio::time::Instant;

use crate::error::Result;

/// The longest a refused start waits for the other terminal, as the original's default.
pub const LIVE_REFUSAL_WAIT: Duration = Duration::from_millis(5000);
/// How long to wait before the host is asked again.
pub const LIVE_REFUSAL_POLL: Duration = Duration::from_millis(250);

/// `unsettledRefusal()`
#[must_use]
pub const fn unsettled_refusal() -> LiveRefusal {
    LiveRefusal {
        outcome: LiveRefusalOutcome::NotSettled,
        ran_for_ms: 0,
        live_session_ids: None,
    }
}

/// `siblingHostRemoval`
#[must_use]
pub fn sibling_host_removal(
    sibling_id: &str,
    held_here: &[String],
    live_session_ids: Option<&[String]>,
) -> SiblingHostRemoval {
    if held_here.iter().any(|session_id| session_id == sibling_id) {
        return SiblingHostRemoval::AtExit;
    }
    match live_session_ids {
        Some(live) if !live.iter().any(|session_id| session_id == sibling_id) => {
            SiblingHostRemoval::Now
        }
        _ => SiblingHostRemoval::Keep,
    }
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
) -> LiveRefusal {
    let started = Instant::now();
    let mut last_seen = None;
    let outcome = settle(host, input, started + wait, poll, &mut last_seen).await;
    LiveRefusal {
        outcome: outcome.unwrap_or_else(|stopped| stopped),
        ran_for_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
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
    let mut records = snapshot
        .map_err(|_| LiveRefusalOutcome::CouldNotAsk)?
        .sessions;
    records.retain(|record| {
        record.alive
            && record.task_id.as_ref() == Some(&input.task_id)
            && record.session_id != input.session_id
    });
    *last_seen = Some(
        records
            .iter()
            .map(|record| record.session_id.clone())
            .collect(),
    );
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
    let not_held: Vec<String> = ids
        .filter(|session_id| !held.contains(session_id))
        .collect();
    let has_unowned = !not_held.is_empty();
    if has_unowned {
        let running = host
            .running_record_ids(&input.project_id)
            .map_err(|_| CouldNotAsk)?;
        if not_held
            .iter()
            .any(|session_id| running.contains(session_id))
        {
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
            return Ok(if has_unowned {
                EndedUnowned
            } else {
                ClearedByWait
            });
        }
        if Instant::now() >= deadline {
            return Ok(StillLive);
        }
        tokio::time::sleep(poll).await;
    }
}

#[cfg(test)]
mod tests;
