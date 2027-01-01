//! Moves running sessions to another account, each at the first moment nothing of its work is lost.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::AgentAccount;
use tokio::runtime::Handle;
use tokio::time::Instant;

use crate::error::AccountError;
use crate::login::identity::{login_of, same_login};
use crate::service::background::{SerialQueue, Timer};
use crate::words::words;

words! {
    /// What a running session is for.
    pub enum RunningSessionKind {
        Task = "task",
        CommandTerminal = "command-terminal",
        Workflow = "workflow",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningSession {
    pub session_id: String,
    pub kind: RunningSessionKind,
    pub project_id: String,
    /// The task it works on, or the workflow.
    pub owner_id: String,
    pub agent: String,
    /// `None` when accounts do not apply to it.
    pub account_id: Option<String>,
}

words! {
    /// A moment a session can be started again.
    pub enum SafePoint {
        /// Its turn is over.
        Idle = "idle",
        /// A tool ended, and its result is written.
        BetweenTools = "between-tools",
    }
}

words! {
    /// How starting a session again went.
    pub enum RestartOutcome {
        Moved = "moved",
        /// The session left its safe point. It is asked again.
        Deferred = "deferred",
        Failed = "failed",
    }
}

words! {
    /// Who asked for a move.
    #[derive(Default)]
    pub enum MoveOrigin {
        /// The user, with Switch to.
        #[default]
        Switch = "switch",
        /// The order Automatic, whose first account is another one now.
        Follow = "follow",
    }
}

/// The running sessions.
pub trait SessionAccountMoverHost: Send + Sync + 'static {
    fn list_running(&self, agent: &str) -> Vec<RunningSession>;
    fn find_running(&self, session_id: &str) -> Option<RunningSession>;
    /// # Errors
    /// When the accounts cannot be read.
    fn accounts_of(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError>;
    /// Whether the continuation at a usage limit has the session.
    fn is_handled_elsewhere(&self, session_id: &str) -> bool;
    /// `None` when the session cannot move now.
    fn safe_point(&self, session_id: &str) -> Later<Result<Option<SafePoint>, AnyError>>;
    /// Whether the user typed something and did not send it.
    fn has_draft(&self, session_id: &str) -> Later<Result<bool, AnyError>>;
    fn restart_on(
        &self,
        session: RunningSession,
        account_id: String,
        point: SafePoint,
    ) -> Later<Result<RestartOutcome, AnyError>>;
    fn report_failure(&self, error: AnyError);
}

/// How the sessions one request names went.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoveRequestOutcome {
    pub moved: usize,
    /// They wait for their safe point.
    pub pending: usize,
    pub failed: usize,
}

/// When to look again after a tool ended, because its result reaches the transcript later.
pub const RECHECK_AFTER_TOOL_END: [Duration; 5] = [
    Duration::from_millis(150),
    Duration::from_millis(300),
    Duration::from_millis(600),
    Duration::from_millis(1200),
    Duration::from_millis(2500),
];

/// How long after a tool's end a session still counts as between two. It outlasts the last of
/// [`RECHECK_AFTER_TOOL_END`].
pub const BETWEEN_TOOLS_SAFE_FOR: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingMove {
    target: String,
    agent: String,
    origin: MoveOrigin,
}

#[derive(Default)]
struct State {
    pending: IndexMap<String, PendingMove>,
    /// The sessions a look is queued for.
    queued: HashSet<String>,
    /// The looks to come of each session, under a number of their own.
    rechecks: HashMap<String, (u64, Timer)>,
    last_serial: u64,
    disposed: bool,
}

impl State {
    fn forget(&mut self, session_id: &str) {
        self.pending.shift_remove(session_id);
        self.rechecks.remove(session_id);
    }

    fn target_of(&self, session_id: &str) -> Option<&str> {
        self.pending
            .get(session_id)
            .map(|pending| pending.target.as_str())
    }
}

struct Inner {
    host: Arc<dyn SessionAccountMoverHost>,
    runtime: Handle,
    queue: SerialQueue,
    state: Mutex<State>,
}

/// How one look at a session went.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Attempt {
    Moved,
    Pending,
    Failed,
    /// There is nothing to move any more.
    Dropped,
}

fn is_on_account(session: &RunningSession, account_id: &str, accounts: &[AgentAccount]) -> bool {
    if session.account_id.as_deref() == Some(account_id) {
        return true;
    }
    let find = |id: &str| accounts.iter().find(|account| account.id == id);
    let current = session.account_id.as_deref().and_then(find);
    current
        .zip(find(account_id))
        .is_some_and(|(current, target)| same_login(&login_of(current), &login_of(target)))
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn request(
        self: &Arc<Self>,
        agent: &str,
        target: &str,
        origin: MoveOrigin,
    ) -> Result<Later<Result<MoveRequestOutcome, AccountError>>, AccountError> {
        let accounts = self.host.accounts_of(agent)?;
        let running = self.host.list_running(agent);
        let mut named = Vec::new();
        // Held until the work is queued, so that the queue has the order the targets were named in.
        let mut state = self.state();
        for session in running {
            if session.account_id.is_none() {
                continue;
            }
            if is_on_account(&session, target, &accounts) {
                state.forget(&session.session_id);
                continue;
            }
            let pending = PendingMove {
                target: target.to_owned(),
                agent: agent.to_owned(),
                origin,
            };
            state.pending.insert(session.session_id.clone(), pending);
            named.push(session.session_id);
        }
        let (inner, agent, target) = (Arc::clone(self), agent.to_owned(), target.to_owned());
        Ok(self.queue.run(async move {
            let mut outcome = MoveRequestOutcome::default();
            for session_id in named {
                match inner.attempt(&session_id).await? {
                    Attempt::Moved => outcome.moved += 1,
                    Attempt::Failed => outcome.failed += 1,
                    Attempt::Pending => {
                        outcome.pending += 1;
                        inner.schedule_rechecks(&session_id);
                    }
                    Attempt::Dropped => {}
                }
            }
            let MoveRequestOutcome { moved, pending, failed } = outcome;
            tracing::info!(
                "[ACCOUNTS] {origin} move request for {agent} to account {target}: {moved} moved now, {pending} wait, {failed} failed"
            );
            Ok(outcome)
        }))
    }

    fn check(self: &Arc<Self>, state: &mut State, session_id: &str) {
        if state.disposed
            || !state.pending.contains_key(session_id)
            || !state.queued.insert(session_id.to_owned())
        {
            return;
        }
        let (inner, session_id) = (Arc::clone(self), session_id.to_owned());
        drop(self.queue.run(async move {
            inner.state().queued.remove(&session_id);
            if let Err(error) = inner.attempt(&session_id).await {
                inner.host.report_failure(error.into());
            }
        }));
    }

    fn schedule_rechecks(self: &Arc<Self>, session_id: &str) {
        let mut state = self.state();
        if state.disposed || !state.pending.contains_key(session_id) {
            return;
        }
        state.last_serial += 1;
        let serial = state.last_serial;
        let (inner, id) = (Arc::downgrade(self), session_id.to_owned());
        let start = Instant::now();
        let timer = Timer::start(&self.runtime, async move {
            for delay in RECHECK_AFTER_TOOL_END {
                tokio::time::sleep_until(start + delay).await;
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                let mut state = inner.state();
                // The timer may be past its wait at the moment it is taken away.
                if state
                    .rechecks
                    .get(&id)
                    .is_none_or(|(current, _)| *current != serial)
                {
                    return;
                }
                inner.check(&mut state, &id);
            }
        });
        state
            .rechecks
            .insert(session_id.to_owned(), (serial, timer));
    }

    async fn attempt(self: &Arc<Self>, session_id: &str) -> Result<Attempt, AccountError> {
        let target = {
            let state = self.state();
            match state.target_of(session_id) {
                Some(target) if !state.disposed => target.to_owned(),
                _ => return Ok(Attempt::Dropped),
            }
        };
        let Some(session) = self.host.find_running(session_id) else {
            self.state().forget(session_id);
            return Ok(Attempt::Dropped);
        };
        if session.account_id.as_deref() == Some(target.as_str())
            || is_on_account(&session, &target, &self.host.accounts_of(&session.agent)?)
        {
            self.state().forget(session_id);
            return Ok(Attempt::Dropped);
        }
        if self.host.is_handled_elsewhere(session_id)
            || self.host.safe_point(session_id).await?.is_none()
            || self.host.has_draft(session_id).await?
        {
            return Ok(Attempt::Pending);
        }
        {
            let state = self.state();
            match state.target_of(session_id) {
                Some(current) if !state.disposed => {
                    if current != target {
                        return Ok(Attempt::Pending);
                    }
                }
                _ => return Ok(Attempt::Dropped),
            }
        }
        let Some(point) = self.host.safe_point(session_id).await? else {
            return Ok(Attempt::Pending);
        };
        let restarted = self.host.restart_on(session, target.clone(), point).await;
        let outcome = restarted.unwrap_or_else(|error| {
            self.host.report_failure(error);
            RestartOutcome::Failed
        });
        let attempt = match outcome {
            RestartOutcome::Deferred => return Ok(Attempt::Pending),
            RestartOutcome::Moved => Attempt::Moved,
            RestartOutcome::Failed => Attempt::Failed,
        };
        let newer = {
            let mut state = self.state();
            let after = state.pending.get(session_id).cloned();
            match after {
                Some(after) if after.target == target => {
                    state.forget(session_id);
                    None
                }
                // The session has a new id now, so the later request names it again.
                Some(after) if attempt == Attempt::Moved => {
                    state.forget(session_id);
                    Some(after)
                }
                _ => None,
            }
        };
        if let Some(newer) = newer {
            self.request_again(&newer)?;
        }
        Ok(attempt)
    }

    /// Never waited for: it runs after the work that asks for it, on the same queue.
    ///
    /// As in the original, accounts that cannot be read end the work that asks.
    fn request_again(self: &Arc<Self>, newer: &PendingMove) -> Result<(), AccountError> {
        let asked = self.request(&newer.agent, &newer.target, newer.origin)?;
        let host = Arc::clone(&self.host);
        self.runtime.spawn(async move {
            if let Err(error) = asked.await {
                host.report_failure(error.into());
            }
        });
        Ok(())
    }
}

/// `SessionAccountMover`. The app has one. Dropping it cancels every move that still waits.
pub struct SessionAccountMover(Arc<Inner>);

impl fmt::Debug for SessionAccountMover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionAccountMover")
            .finish_non_exhaustive()
    }
}

impl SessionAccountMover {
    /// The moves run on `runtime`.
    #[must_use]
    pub fn new(host: Arc<dyn SessionAccountMoverHost>, runtime: Handle) -> Self {
        Self(Arc::new(Inner {
            host,
            queue: SerialQueue::new(runtime.clone()),
            runtime,
            state: Mutex::default(),
        }))
    }

    /// Moves every running session of the agent to the account, now or at its next safe point. That goes on
    /// whether or not the answer is waited for.
    ///
    /// # Errors
    /// When the accounts cannot be read, and then nothing moves. The answer is an error when a session cannot be
    /// looked at, and the sessions after it only wait.
    pub fn request(
        &self,
        agent: &str,
        target_account_id: &str,
        origin: MoveOrigin,
    ) -> Result<Later<Result<MoveRequestOutcome, AccountError>>, AccountError> {
        self.0.request(agent, target_account_id, origin)
    }

    /// Takes back the moves the order Automatic asked for.
    pub fn cancel_following(&self, agent: &str) {
        let mut state = self.0.state();
        let followed: Vec<String> = state
            .pending
            .iter()
            .filter(|(_, pending)| pending.agent == agent && pending.origin == MoveOrigin::Follow)
            .map(|(session_id, _)| session_id.clone())
            .collect();
        for session_id in followed {
            state.forget(&session_id);
        }
    }

    /// Looks whether a session that waits can move now.
    pub fn check(&self, session_id: &str) {
        self.0.check(&mut self.0.state(), session_id);
    }

    /// Looks again a few times, because a tool of the session ended.
    pub fn note_tool_ended(&self, session_id: &str) {
        self.0.schedule_rechecks(session_id);
    }

    /// Takes back those looks, because the session goes on.
    pub fn drop_rechecks(&self, session_id: &str) {
        self.0.state().rechecks.remove(session_id);
    }

    #[must_use]
    pub fn is_pending(&self, session_id: &str) -> bool {
        self.0.state().pending.contains_key(session_id)
    }

    /// The session is gone.
    pub fn forget(&self, session_id: &str) {
        self.0.state().forget(session_id);
    }

    pub fn dispose(&self) {
        let mut state = self.0.state();
        state.disposed = true;
        state.pending.clear();
        state.rechecks.clear();
    }
}

impl Drop for SessionAccountMover {
    fn drop(&mut self) {
        self.dispose();
    }
}
