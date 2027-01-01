//! `src/main/remote/live-spawn-refusal.ts`: a host refused to start an agent because another terminal of the
//! task is alive there, and this finds out what became of that one.
//!
//! It is one of three. One that still exits after its kill is waited for. One that the app has let go of and that did
//! not exit is ended, once it had its time. And one that nothing here knows is ended too, unless a record says that it
//! runs, because that agent waits to be taken back. A terminal that a session uses is never ended, and a host or a
//! record that cannot be read ends nothing.
//!
//! What ends terminals that were let go of is in the desktop app from `4d7af200c` on and not in 0.74.0.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::KILL_GRACE;
use kangentic_pty_lifecycle::remote_sessions::{
    LetGoTerminal, LiveRefusalInput, SiblingHostRemoval,
};
use kangentic_pty_lifecycle::spawn::start_error::{LiveRefusal, LiveRefusalOutcome, OldKill};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{HelperSessionRecord, HelperSnapshot};
use tokio::time::Instant;

use crate::error::Result;

/// The longest a refused start waits for the other terminal, as the original's default.
pub const LIVE_REFUSAL_WAIT: Duration = Duration::from_millis(5000);
/// How long to wait before the host is asked again.
pub const LIVE_REFUSAL_POLL: Duration = Duration::from_millis(250);

const KILL_GRACE_MS: i128 = KILL_GRACE.as_millis().cast_signed();

/// `unsettledRefusal()`
#[must_use]
pub const fn unsettled_refusal() -> LiveRefusal {
    LiveRefusal {
        outcome: LiveRefusalOutcome::NotSettled,
        ran_for_ms: 0,
        old_kill: None,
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

/// What the session manager knows of the terminals on a host that no session uses any more. It may be asked from any
/// thread.
pub trait LetGoTerminals: Send + Sync {
    /// Those not heard to have exited, by session.
    fn let_go(&self, host_id: &str) -> IndexMap<String, LetGoTerminal>;
    /// Sends the ordinary kill to one that never got it.
    fn kill(&self, host_id: &str, session_id: &str);
    /// The host says that it is gone, with its exit code when it has one. Its own exit may still be on its way.
    fn settle_gone(&self, host_id: &str, session_id: &str, exit_code: Option<i64>);
}

/// `LiveSpawnRefusalDeps`: what is asked to settle a refusal.
pub trait LiveRefusalHost: Send + Sync {
    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>>;
    /// The sessions whose terminals this app holds on the host.
    fn held_here(&self, host_id: &str) -> HashSet<String>;
    /// Of those, the ones it has let go of.
    fn let_go(&self) -> &dyn LetGoTerminals;
    /// The clock that the times of [`LetGoTerminal`] are of.
    fn now_ms(&self) -> i64;
    /// The sessions the project's records say are running.
    ///
    /// # Errors
    /// When the records cannot be read.
    fn running_record_ids(&self, project_id: &str) -> Result<HashSet<String>>;
    /// Ends the terminals, and says how many there were. That is none for one this app holds, unless it is still let go
    /// of when the host has answered.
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
    let mut settling = Settling {
        host,
        input,
        deadline: started + wait,
        last_seen: None,
        old_kill: None,
        let_go_seen_at: HashMap::new(),
        said_gone: HashSet::new(),
        hung_up: HashSet::new(),
    };
    let outcome = settling.settle(poll).await;
    LiveRefusal {
        outcome: outcome.unwrap_or_else(|stopped| stopped),
        ran_for_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
        old_kill: settling.old_kill,
        live_session_ids: settling.last_seen,
    }
}

/// One refusal while it is settled.
struct Settling<'a> {
    host: &'a dyn LiveRefusalHost,
    input: &'a LiveRefusalInput,
    /// One for every wait, so that an end and the looks after it never add up to two.
    deadline: Instant,
    last_seen: Option<Vec<String>>,
    old_kill: Option<OldKill>,
    /// The terminals that were let go of and seen alive, with the time each was seen first.
    let_go_seen_at: HashMap<String, i64>,
    /// The host said that these are gone, which is told once.
    said_gone: HashSet<String>,
    hung_up: HashSet<String>,
}

/// An `Err` only leaves early.
type Step<T> = std::result::Result<T, LiveRefusalOutcome>;

impl Settling<'_> {
    fn let_go(&self) -> IndexMap<String, LetGoTerminal> {
        self.host.let_go().let_go(&self.input.host_id)
    }

    /// The task's other terminals that are alive. It also takes in what the host says of those that were let go of.
    async fn live_beside(&mut self) -> Step<Vec<String>> {
        // Read before the host is asked, so that none is judged by an answer older than its end.
        let let_go_before = self.let_go();
        let snapshot = self.host.snapshot(&self.input.host_id).await;
        let sessions = snapshot
            .map_err(|_| LiveRefusalOutcome::CouldNotAsk)?
            .sessions;
        let beside = sessions.iter().filter(|record| {
            record.alive
                && record.task_id.as_ref() == Some(&self.input.task_id)
                && record.session_id != self.input.session_id
        });
        let live: Vec<String> = beside.map(|record| record.session_id.clone()).collect();
        self.last_seen = Some(live.clone());
        self.note_let_go(&live);
        self.settle_gone(let_go_before.keys(), &sessions);
        Ok(live)
    }

    fn note_let_go(&mut self, live: &[String]) {
        let let_go = self.let_go();
        for session_id in live {
            let Some(terminal) = let_go.get(session_id) else {
                continue;
            };
            let now_ms = self.host.now_ms();
            self.let_go_seen_at
                .entry(session_id.clone())
                .or_insert(now_ms);
            self.old_kill
                .get_or_insert_with(|| OldKill::of(*terminal, now_ms));
        }
    }

    /// Tells of the task's terminals that are gone. One the host has no record of is gone only when it was seen alive
    /// here: an older program forgets the record of a live one when its session is removed.
    fn settle_gone<'b>(
        &mut self,
        let_go: impl Iterator<Item = &'b String>,
        sessions: &[HelperSessionRecord],
    ) {
        for session_id in let_go {
            let mut records = sessions.iter();
            let record = records.find(|record| record.session_id == *session_id);
            let is_gone = record.map_or_else(
                || self.let_go_seen_at.contains_key(session_id),
                |record| !record.alive && record.task_id.as_ref() == Some(&self.input.task_id),
            );
            if is_gone && self.said_gone.insert(session_id.clone()) {
                let exit_code = record.and_then(|record| record.exit_code);
                let host_id = &self.input.host_id;
                self.host
                    .let_go()
                    .settle_gone(host_id, session_id, exit_code);
            }
        }
    }

    /// Those of them that had their time to exit, counted from their kill or from when they were first seen. Each comes
    /// with whether its kill was sent.
    fn past_grace(&self, live: &[String]) -> Vec<(String, bool)> {
        let let_go = self.let_go();
        let now_ms = self.host.now_ms();
        let past = live.iter().filter_map(|session_id| {
            let terminal = let_go
                .get(session_id)
                .filter(|terminal| !terminal.parked && !self.hung_up.contains(session_id))?;
            let seen_at_ms = self.let_go_seen_at.get(session_id).copied();
            let from_ms = terminal.kill_sent_at_ms.or(seen_at_ms).unwrap_or(now_ms);
            let is_past = i128::from(now_ms) - i128::from(from_ms) >= KILL_GRACE_MS;
            is_past.then(|| (session_id.clone(), terminal.kill_sent_at_ms.is_some()))
        });
        past.collect()
    }

    fn running_record_ids(&self) -> Step<HashSet<String>> {
        let running = self.host.running_record_ids(&self.input.project_id);
        running.map_err(|_| LiveRefusalOutcome::CouldNotAsk)
    }

    async fn hang_up(
        &self,
        session_ids: HashSet<String>,
        keep_session_ids: HashSet<String>,
    ) -> Result<usize> {
        let ended = self.host.hang_up(HangUp {
            host_id: self.input.host_id.clone(),
            project_id: self.input.project_id.clone(),
            session_ids,
            keep_session_ids,
            wait: self.deadline.saturating_duration_since(Instant::now()),
        });
        ended.await
    }

    async fn settle(&mut self, poll: Duration) -> Step<LiveRefusalOutcome> {
        use LiveRefusalOutcome::{
            Cleared, ClearedByWait, EndedLetGo, EndedUnowned, HangupFailed, PendingTakeBack,
            StillLive,
        };
        let live = self.live_beside().await?;
        if live.is_empty() {
            return Ok(Cleared);
        }
        let held = self.host.held_here(&self.input.host_id);
        let live_count = live.len();
        let not_held: HashSet<String> = live
            .into_iter()
            .filter(|session_id| !held.contains(session_id))
            .collect();
        let has_unowned = !not_held.is_empty();
        if has_unowned {
            let running = self.running_record_ids()?;
            if !not_held.is_disjoint(&running) {
                return Ok(PendingTakeBack);
            }
            let none_held = not_held.len() == live_count;
            let ended = self.hang_up(not_held, running).await;
            ended.map_err(|_| HangupFailed)?;
            if none_held {
                self.last_seen = Some(Vec::new());
                return Ok(EndedUnowned);
            }
        }
        let mut ended_let_go = false;
        loop {
            let live = self.live_beside().await?;
            if live.is_empty() {
                return Ok(match (ended_let_go, has_unowned) {
                    (true, _) => EndedLetGo,
                    (false, true) => EndedUnowned,
                    (false, false) => ClearedByWait,
                });
            }
            if self.end_let_go(&live).await? {
                ended_let_go = true;
                continue;
            }
            if Instant::now() >= self.deadline {
                return Ok(StillLive);
            }
            tokio::time::sleep(poll).await;
        }
    }

    /// Ends the terminals that were let go of and had their time. One without a kill gets that first. Whether any was
    /// ended for good.
    async fn end_let_go(&mut self, live: &[String]) -> Step<bool> {
        let past_grace = self.past_grace(live);
        if past_grace.is_empty() {
            return Ok(false);
        }
        let running = self.running_record_ids()?;
        let mut to_hang_up = HashSet::new();
        for (session_id, is_kill_sent) in past_grace {
            if running.contains(&session_id) {
                continue;
            }
            if is_kill_sent {
                to_hang_up.insert(session_id);
            } else {
                let host_id = &self.input.host_id;
                self.host.let_go().kill(host_id, &session_id);
            }
        }
        if to_hang_up.is_empty() {
            return Ok(false);
        }
        let Ok(ended) = self.hang_up(to_hang_up.clone(), running).await else {
            // It fails for a terminal that lives on, and for a host that could not be asked. So that one is asked.
            return Err(if self.live_beside().await?.is_empty() {
                LiveRefusalOutcome::EndedLetGo
            } else {
                LiveRefusalOutcome::LetGoOutlived
            });
        };
        if ended == 0 {
            return Ok(false);
        }
        self.hung_up.extend(to_hang_up);
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
