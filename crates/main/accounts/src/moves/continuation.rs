//! Goes on with a session whose account is at its usage limit, or is refused, on the next account with room.
//!
//! A percentage alone never moves one. Its turn has to fail at a limit, and a read of its account, at most a minute old,
//! has to show that it is full. An account that still reads near full is left to its next read. Then the accounts with
//! room are read, and after them the full ones, because the provider can have reset one early. A session that no account
//! can take waits until one frees, until it is answered, or until nothing is left to wait for.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_config::outside::Later;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentAccount, AgentAccountContinuationReason, AgentAccountsConfig, Number,
};
use tokio::runtime::Handle;

use crate::error::AccountError;
use crate::login::identity::filled;
use crate::moves::order::{
    first_reset, has_room, is_near_full, next_account_with_room, next_full_account,
    top_account_with_room,
};
use crate::report::{AccountReports, caught_of};
use crate::service::background::begin_at_once;
use crate::words::words;

/// What a session is told when it goes on in the middle of its work.
pub const CONTINUE_PROMPT: &str = "Continue.";

const SETTING_IS_OFF: &str = "Automatically switch is off";
const NO_OTHER_ACCOUNT: &str = "no other account is listed";

words! {
    pub enum ContinuationOutcome {
        Continued = "continued",
        /// No account has room.
        Waiting = "waiting",
        /// The session stays as it is.
        Ignored = "ignored",
    }
}

words! {
    /// How new a read of an account has to be.
    pub enum UsageFreshness {
        /// It is read now.
        Now = "now",
        /// One read counts for all sessions that are decided at the same time.
        Shared = "shared",
    }
}

words! {
    /// What becomes of a session that did not move, as the log says it.
    pub enum NotMoved {
        Waits = "waits",
        LeftAlone = "left alone",
    }
}

/// A task's session, with the account it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitedSession {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub agent: String,
    pub account_id: String,
    /// Whether it started with an earlier conversation.
    pub resuming: bool,
}

/// The sessions, the accounts and the notices.
pub trait AccountContinuationHost: Send + Sync + 'static {
    fn read_config(&self) -> AgentAccountsConfig;
    /// `None` when it is not running, or is no task's.
    fn find_task_session(&self, session_id: &str) -> Option<LimitedSession>;
    /// Whether the agent can go on with a conversation on another account.
    fn can_continue(&self, agent: &str) -> bool;
    fn is_usage_limit_failure(&self, agent: &str, detail: &str) -> bool;
    /// Whether the provider refuses the account itself.
    fn is_plan_refusal(&self, agent: &str, detail: &str) -> bool;
    /// # Errors
    /// When the mark cannot be stored.
    fn mark_refused(&self, session: &LimitedSession, detail: &str) -> Result<(), AnyError>;
    fn notify_refused_waiting(&self, session: &LimitedSession);
    /// The agent's accounts in the order they run.
    ///
    /// # Errors
    /// When they cannot be read.
    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError>;
    /// An account by its id, one the list leaves out included.
    ///
    /// # Errors
    /// When it cannot be read.
    fn account_by_id(&self, account_id: &str) -> Result<Option<AgentAccount>, AnyError>;
    fn read_usage_now(
        &self,
        account_id: &str,
        freshness: UsageFreshness,
    ) -> Later<Result<(), AnyError>>;
    /// What the session was started with.
    fn opening_prompt(&self, session: &LimitedSession) -> Option<String>;
    /// Starts the session again on the account. False when that did not happen.
    fn continue_on(
        &self,
        session: LimitedSession,
        account_id: String,
        prompt: Option<String>,
    ) -> Later<Result<bool, AnyError>>;
    fn notify_switched(
        &self,
        session: &LimitedSession,
        account: &AgentAccount,
        reason: AgentAccountContinuationReason,
    );
    /// `first_free` is the account that frees first, with the second it does.
    fn notify_all_full(&self, agent: &str, first_free: Option<(&AgentAccount, Number)>);
    fn on_waiting(&self, session: &LimitedSession);
    /// Writes down why a session at its limit, or on a refused account, did not move. `reason` names accounts by
    /// their id and never by their email.
    fn log_not_moved(&self, session: &LimitedSession, outcome: NotMoved, reason: &str);
    /// Whole seconds since 1970.
    fn now_seconds(&self) -> Number;
}

#[derive(Clone)]
struct Waiting {
    session: LimitedSession,
    prompt: Option<String>,
    /// Its account is refused, and not only full.
    refused: bool,
}

#[derive(Default)]
struct State {
    in_flight: HashSet<String>,
    /// The sessions of `in_flight` that were answered meanwhile, which are not started again.
    answered_in_flight: HashSet<String>,
    waiting: IndexMap<String, Waiting>,
    /// The sessions whose turn failed at a limit while their account only read near full, with their prompt. Nobody
    /// knows yet that they are at their limit.
    unconfirmed: IndexMap<String, Option<String>>,
    start_checked: HashSet<String>,
    /// The agents the user was told about since one of their accounts last had room.
    all_full_notified: HashSet<String>,
}

struct Inner {
    host: Arc<dyn AccountContinuationHost>,
    reports: Arc<AccountReports>,
    runtime: Handle,
    state: Mutex<State>,
}

/// The one decision about a session that is under way.
struct InFlight(Arc<Inner>, String);

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.in_flight.remove(&self.1);
        state.answered_in_flight.remove(&self.1);
    }
}

/// An account's stored usage for the log. When it was read tells a new reading from one that a failed read left.
fn usage_for_log(account: &AgentAccount) -> String {
    let windows: Vec<String> = account
        .last_usage
        .iter()
        .flatten()
        .map(|window| {
            let used = js::round(window.used_percentage.get());
            format!("{} {used}%", window.id)
        })
        .collect();
    let windows = match windows.as_slice() {
        [] => "no reading".to_owned(),
        windows => windows.join(", "),
    };
    let read_at = account.last_usage_at.as_deref().unwrap_or("never");
    format!("account {}: {windows}, read {read_at}", account.id)
}

/// A second since 1970 as the log shows it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a time beyond the range is refused by the next step"
)]
fn iso_of(seconds: Number) -> Option<String> {
    let time = Timestamp::from_millisecond((seconds.get() * 1000.0) as i64);
    time.ok().map(js::to_iso_string)
}

/// Why a session is decided about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cause {
    /// Its account was full as it started, or while it waited.
    Full,
    /// Its turn failed at a limit, so an account that reads near full is looked at again with its next read.
    TurnFailed,
    Refused,
}

/// What an event asks for.
enum Next {
    Ignore,
    Decide(LimitedSession, Option<String>, Cause),
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, what: &str, error: &AccountError) -> ContinuationOutcome {
        tracing::warn!("[ACCOUNTS] {what}: {error}");
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), "continuation".to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reports.failures.report(&caught_of(error), details);
        ContinuationOutcome::Ignored
    }

    /// `None` while another decision about the session is under way.
    fn start(self: &Arc<Self>, session: &LimitedSession) -> Option<InFlight> {
        let is_first = self.state().in_flight.insert(session.session_id.clone());
        is_first.then(|| InFlight(Arc::clone(self), session.session_id.clone()))
    }

    fn account_of(&self, session: &LimitedSession) -> Result<Option<AgentAccount>, AccountError> {
        let ordered = self.host.ordered(&session.agent)?;
        let listed = ordered
            .into_iter()
            .find(|account| account.id == session.account_id);
        match listed {
            Some(account) => Ok(Some(account)),
            None => Ok(self.host.account_by_id(&session.account_id)?),
        }
    }

    fn waiting_prompt(&self, session_id: &str) -> String {
        let waiting = self.state().waiting.get(session_id).cloned();
        // One that waits with no prompt goes on with the plain one.
        let prompt = waiting.and_then(|waiting| waiting.prompt);
        prompt.unwrap_or_else(|| CONTINUE_PROMPT.to_owned())
    }

    fn after_turn_failure(&self, session_id: &str, detail: &str) -> Result<Next, AccountError> {
        let Some(session) = self.host.find_task_session(session_id) else {
            return Ok(Next::Ignore);
        };
        let is_refusal = self.host.is_plan_refusal(&session.agent, detail);
        if is_refusal {
            self.host.mark_refused(&session, detail)?;
        }
        if !self.host.can_continue(&session.agent) {
            return Ok(Next::Ignore);
        }
        if !is_refusal {
            if !self.host.is_usage_limit_failure(&session.agent, detail) {
                return Ok(Next::Ignore);
            }
            if !self.host.read_config().auto_switch_at_limit {
                self.left_alone(&session, SETTING_IS_OFF);
                return Ok(Next::Ignore);
            }
        }
        // It was stopped again after an answer, so a decision that still runs for it goes on.
        self.state().answered_in_flight.remove(session_id);
        let cause = if is_refusal {
            Cause::Refused
        } else {
            Cause::TurnFailed
        };
        let prompt = Some(self.waiting_prompt(session_id));
        Ok(Next::Decide(session, prompt, cause))
    }

    fn left_alone(&self, session: &LimitedSession, reason: &str) {
        self.host
            .log_not_moved(session, NotMoved::LeftAlone, reason);
    }

    fn after_start(&self, session_id: &str) -> Result<Next, AccountError> {
        if self.state().start_checked.contains(session_id) {
            return Ok(Next::Ignore);
        }
        let Some(session) = self.host.find_task_session(session_id) else {
            return Ok(Next::Ignore);
        };
        // On its own, so that the state is not locked while the host is asked.
        let is_first = self.state().start_checked.insert(session_id.to_owned());
        if !is_first
            || !self.host.read_config().auto_switch_at_limit
            || !session.resuming
            || !self.host.can_continue(&session.agent)
        {
            return Ok(Next::Ignore);
        }
        let Some(account) = self.account_of(&session)? else {
            return Ok(Next::Ignore);
        };
        if filled(account.refused_at.as_deref()).is_some() {
            let prompt = self.host.opening_prompt(&session);
            return Ok(Next::Decide(session, prompt, Cause::Refused));
        }
        let now = self.host.now_seconds();
        if has_room(&account, now) && !is_near_full(&account, now) {
            return Ok(Next::Ignore);
        }
        let prompt = self.host.opening_prompt(&session);
        Ok(Next::Decide(session, prompt, Cause::Full))
    }

    /// Starts what an event asks for. It goes on whether or not the answer is waited for.
    fn go_on(self: &Arc<Self>, next: Result<Next, AccountError>) -> Later<ContinuationOutcome> {
        let next = next.unwrap_or_else(|error| {
            self.report(
                "Could not check a session for its usage limit or a refused account",
                &error,
            );
            Next::Ignore
        });
        match next {
            Next::Ignore => Box::pin(std::future::ready(ContinuationOutcome::Ignored)),
            Next::Decide(session, prompt, cause) => self.decide(session, prompt, cause),
        }
    }

    fn decide(
        self: &Arc<Self>,
        session: LimitedSession,
        prompt: Option<String>,
        cause: Cause,
    ) -> Later<ContinuationOutcome> {
        // Taken before the first wait, because the mover asks who has the session.
        let Some(in_flight) = self.start(&session) else {
            return Box::pin(std::future::ready(ContinuationOutcome::Ignored));
        };
        if cause != Cause::Refused {
            self.state().unconfirmed.shift_remove(&session.session_id);
        }
        let inner = Arc::clone(self);
        begin_at_once(&self.runtime, async move {
            let decided = if cause == Cause::Refused {
                inner.past_refusal(&session, prompt).await
            } else {
                inner.past_limit(&session, prompt, cause).await
            };
            let outcome = decided.unwrap_or_else(|error| {
                let what = if cause == Cause::Refused {
                    "Could not continue a session its account was refused on"
                } else {
                    "Could not continue a session at its usage limit"
                };
                inner.report(what, &error)
            });
            drop(in_flight);
            outcome
        })
    }

    fn is_waiting(&self, session: &LimitedSession) -> bool {
        self.state().waiting.contains_key(&session.session_id)
    }

    async fn continue_on(
        &self,
        session: &LimitedSession,
        account: &AgentAccount,
        prompt: Option<&str>,
    ) -> Result<bool, AccountError> {
        let prompt = prompt.map(str::to_owned);
        let continued = self
            .host
            .continue_on(session.clone(), account.id.clone(), prompt)
            .await?;
        if continued {
            self.state().waiting.shift_remove(&session.session_id);
        }
        Ok(continued)
    }

    fn was_answered(&self, session: &LimitedSession) -> bool {
        let state = self.state();
        state.answered_in_flight.contains(&session.session_id)
    }

    /// Whether an account besides its own is listed.
    fn has_other_account(&self, session: &LimitedSession) -> Result<bool, AccountError> {
        let ordered = self.host.ordered(&session.agent)?;
        Ok(ordered
            .iter()
            .any(|account| account.id != session.account_id))
    }

    /// Goes on where the session is, because its own account has room again.
    async fn go_on_there(
        &self,
        session: &LimitedSession,
        own: &AgentAccount,
        prompt: Option<&str>,
    ) -> Result<ContinuationOutcome, AccountError> {
        let resumed = self.continue_on(session, own, prompt).await?;
        Ok(if resumed {
            ContinuationOutcome::Continued
        } else {
            ContinuationOutcome::Ignored
        })
    }

    /// `moveToRoom`: moves the session to the next account that a read shows has room. `None` when none has. With
    /// `own_leads` the search begins at the top of the list, and else below the session's own account.
    async fn move_to_room(
        &self,
        session: &LimitedSession,
        prompt: Option<&str>,
        own: Option<&AgentAccount>,
        own_leads: bool,
        reason: AgentAccountContinuationReason,
    ) -> Result<Option<ContinuationOutcome>, AccountError> {
        let own_id = session.account_id.as_str();
        let mut tried = HashSet::from([own_id.to_owned()]);
        loop {
            let listed = self.host.ordered(&session.agent)?;
            // An account that left the list comes first, so that no other row of its login is picked.
            let leader =
                own.filter(|_| own_leads || !listed.iter().any(|account| account.id == own_id));
            let untried: Vec<&AgentAccount> = leader
                .into_iter()
                .chain(
                    listed
                        .iter()
                        .filter(|account| leader.is_none() || account.id != own_id),
                )
                .filter(|account| account.id == own_id || !tried.contains(&account.id))
                .collect();
            let now = self.host.now_seconds();
            let candidate = next_account_with_room(&untried, own_id, now)
                .or_else(|| next_full_account(&untried, own_id, now));
            let Some(candidate) = candidate.map(|account| account.id.clone()) else {
                return Ok(None);
            };
            self.host
                .read_usage_now(&candidate, UsageFreshness::Shared)
                .await?;
            if self.was_answered(session) {
                return Ok(Some(ContinuationOutcome::Ignored));
            }
            let ordered = self.host.ordered(&session.agent)?;
            let fresh = ordered.iter().find(|account| account.id == candidate);
            let Some(fresh) = fresh.filter(|account| has_room(account, self.host.now_seconds()))
            else {
                tried.insert(candidate);
                continue;
            };
            let outcome = self.go_on_there(session, fresh, prompt).await?;
            if outcome == ContinuationOutcome::Continued {
                self.host.notify_switched(session, fresh, reason);
            }
            return Ok(Some(outcome));
        }
    }

    /// `decideRefused`. Its own account is not read: the mark leaves it no room, whatever its usage is.
    async fn past_refusal(
        &self,
        session: &LimitedSession,
        prompt: Option<String>,
    ) -> Result<ContinuationOutcome, AccountError> {
        let own = self.account_of(session)?;
        if let Some(own) = &own
            && self.is_waiting(session)
            && has_room(own, self.host.now_seconds())
        {
            return self.go_on_there(session, own, prompt.as_deref()).await;
        }
        let reason = AgentAccountContinuationReason::NoSubscription;
        let moved = self.move_to_room(session, prompt.as_deref(), own.as_ref(), true, reason);
        if let Some(outcome) = moved.await? {
            return Ok(outcome);
        }
        let was_waiting = self.is_waiting(session);
        self.wait(session, prompt, true)?;
        if !was_waiting {
            self.host.notify_refused_waiting(session);
        }
        Ok(ContinuationOutcome::Waiting)
    }

    /// Leaves the session waiting. The log says why, once for as long as the reason stays.
    fn wait(
        &self,
        session: &LimitedSession,
        prompt: Option<String>,
        refused: bool,
    ) -> Result<(), AccountError> {
        let waiting = Waiting {
            session: session.clone(),
            prompt,
            refused,
        };
        let id = session.session_id.clone();
        let before = self.state().waiting.insert(id, waiting);
        self.host.on_waiting(session);
        if before.is_some_and(|before| before.refused == refused) {
            return Ok(());
        }
        let ordered = self.host.ordered(&session.agent)?;
        let reason = if refused {
            "its account was refused and no other account has room".to_owned()
        } else {
            let until = first_reset(&ordered, self.host.now_seconds())
                .and_then(|(account, resets_at)| Some((&account.id, iso_of(resets_at)?)))
                .map_or_else(
                    || "no reset time is known".to_owned(),
                    |(id, at)| format!("account {id} resets first, at {at}"),
                );
            format!("no other account can take it; {until}")
        };
        self.host.log_not_moved(session, NotMoved::Waits, &reason);
        Ok(())
    }

    /// Drops a session that waits. After one that was at its limit, the user is told of the next limit again.
    fn stop_waiting(&self, session_id: &str) {
        let mut state = self.state();
        if let Some(waiting) = state.waiting.shift_remove(session_id)
            && !waiting.refused
        {
            state.all_full_notified.remove(&waiting.session.agent);
        }
    }

    /// `decide`
    async fn past_limit(
        &self,
        session: &LimitedSession,
        prompt: Option<String>,
        cause: Cause,
    ) -> Result<ContinuationOutcome, AccountError> {
        // One that waits already can still go on with its own account.
        if !self.is_waiting(session) && !self.has_other_account(session)? {
            self.left_alone(session, NO_OTHER_ACCOUNT);
            return Ok(ContinuationOutcome::Ignored);
        }
        // A stored reading with room can be older than the limit. One that says full agrees with the failure.
        let stored = self.account_of(session)?;
        let says_full = stored.is_some_and(|stored| !has_room(&stored, self.host.now_seconds()));
        let freshness = if self.is_waiting(session) || says_full {
            UsageFreshness::Shared
        } else {
            UsageFreshness::Now
        };
        self.host
            .read_usage_now(&session.account_id, freshness)
            .await?;
        if self.was_answered(session) {
            return Ok(ContinuationOutcome::Ignored);
        }
        let Some(own) = self.account_of(session)? else {
            return Ok(ContinuationOutcome::Ignored);
        };
        if has_room(&own, self.host.now_seconds()) {
            return self
                .past_limit_with_room(session, &own, prompt, cause)
                .await;
        }
        let reason = AgentAccountContinuationReason::Limit;
        let moved = self.move_to_room(session, prompt.as_deref(), Some(&own), false, reason);
        if let Some(outcome) = moved.await? {
            self.has_gone_on(session, outcome);
            return Ok(outcome);
        }
        // The last other account can have been removed while this read the usage.
        if !self.has_other_account(session)? {
            self.stop_waiting(&session.session_id);
            self.left_alone(session, NO_OTHER_ACCOUNT);
            return Ok(ContinuationOutcome::Ignored);
        }
        self.wait(session, prompt, false)?;
        let is_news = self.state().all_full_notified.insert(session.agent.clone());
        if is_news {
            let ordered = self.host.ordered(&session.agent)?;
            let first_free = first_reset(&ordered, self.host.now_seconds());
            self.host.notify_all_full(&session.agent, first_free);
        }
        Ok(ContinuationOutcome::Waiting)
    }

    /// Once a session goes on, the user is told of the agent's next limit again.
    fn has_gone_on(&self, session: &LimitedSession, outcome: ContinuationOutcome) {
        if outcome == ContinuationOutcome::Continued {
            self.state().all_full_notified.remove(&session.agent);
        }
    }

    /// The session's account is not full. So it was a short limit that the agent tries again by itself, or the account
    /// that a session waited for is free.
    async fn past_limit_with_room(
        &self,
        session: &LimitedSession,
        own: &AgentAccount,
        prompt: Option<String>,
        cause: Cause,
    ) -> Result<ContinuationOutcome, AccountError> {
        if self.is_waiting(session) {
            let outcome = self.go_on_there(session, own, prompt.as_deref()).await?;
            self.has_gone_on(session, outcome);
            return Ok(outcome);
        }
        let usage = usage_for_log(own);
        if cause == Cause::TurnFailed && is_near_full(own, self.host.now_seconds()) {
            let id = session.session_id.clone();
            self.state().unconfirmed.insert(id, prompt);
            let reason = format!("its account reads near full, so its next read decides ({usage})");
            self.left_alone(session, &reason);
        } else {
            self.left_alone(session, &format!("its account has room ({usage})"));
        }
        Ok(ContinuationOutcome::Ignored)
    }

    /// Why a session that waits at its limit has no way on any more. Nothing reads the usage of an agent's only
    /// account, so its reset would never be seen.
    fn why_wait_ended(
        &self,
        session: &LimitedSession,
    ) -> Result<Option<&'static str>, AccountError> {
        if !self.host.read_config().auto_switch_at_limit {
            return Ok(Some(SETTING_IS_OFF));
        }
        let Some(own) = self.account_of(session)? else {
            return Ok(Some("its account was removed"));
        };
        let has_way = has_room(&own, self.host.now_seconds()) || self.has_other_account(session)?;
        Ok((!has_way).then_some(NO_OTHER_ACCOUNT))
    }

    async fn recheck(self: &Arc<Self>) -> Result<(), AccountError> {
        let waiting: Vec<String> = self.state().waiting.keys().cloned().collect();
        for session_id in waiting {
            // It is gone when it was answered while an earlier one of this pass was decided.
            let entry = self.state().waiting.get(&session_id).cloned();
            let Some(Waiting {
                prompt, refused, ..
            }) = entry
            else {
                continue;
            };
            let Some(live) = self.host.find_task_session(&session_id) else {
                self.state().waiting.shift_remove(&session_id);
                continue;
            };
            if !refused && let Some(ended) = self.why_wait_ended(&live)? {
                self.stop_waiting(&session_id);
                self.left_alone(&live, ended);
                continue;
            }
            let ordered = self.host.ordered(&live.agent)?;
            if top_account_with_room(&ordered, self.host.now_seconds()).is_some() {
                let cause = if refused { Cause::Refused } else { Cause::Full };
                self.decide(live, prompt, cause).await;
            }
        }
        self.recheck_unconfirmed().await
    }

    /// Decides about the sessions whose account only read near full, now that it may have been read again.
    async fn recheck_unconfirmed(self: &Arc<Self>) -> Result<(), AccountError> {
        let unconfirmed: Vec<String> = self.state().unconfirmed.keys().cloned().collect();
        for session_id in unconfirmed {
            let entry = self.state().unconfirmed.get(&session_id).cloned();
            let Some(prompt) = entry else {
                continue;
            };
            let live = self.host.find_task_session(&session_id);
            let own = match &live {
                Some(live) => self.account_of(live)?,
                None => None,
            };
            if let Some((live, own)) = live.zip(own)
                && self.host.read_config().auto_switch_at_limit
            {
                let now = self.host.now_seconds();
                if !has_room(&own, now) {
                    self.decide(live, prompt, Cause::TurnFailed).await;
                    continue;
                }
                if is_near_full(&own, now) {
                    continue;
                }
            }
            self.state().unconfirmed.shift_remove(&session_id);
        }
        Ok(())
    }
}

/// `AccountContinuation`. The app has one.
pub struct AccountContinuation(Arc<Inner>);

impl fmt::Debug for AccountContinuation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountContinuation")
            .finish_non_exhaustive()
    }
}

impl AccountContinuation {
    /// The decisions run on `runtime`.
    #[must_use]
    pub fn new(
        host: Arc<dyn AccountContinuationHost>,
        reports: Arc<AccountReports>,
        runtime: Handle,
    ) -> Self {
        Self(Arc::new(Inner {
            host,
            reports,
            runtime,
            state: Mutex::default(),
        }))
    }

    /// A turn of the session failed, with the agent's own text.
    pub fn on_turn_failure(&self, session_id: &str, detail: &str) -> Later<ContinuationOutcome> {
        self.0.go_on(self.0.after_turn_failure(session_id, detail))
    }

    /// The session started. Only the first start of a session is looked at.
    pub fn on_session_started(&self, session_id: &str) -> Later<ContinuationOutcome> {
        self.0.go_on(self.0.after_start(session_id))
    }

    /// Whether the session waits here, or is being decided about.
    #[must_use]
    pub fn is_handling(&self, session_id: &str) -> bool {
        let state = self.0.state();
        state.in_flight.contains(session_id) || state.waiting.contains_key(session_id)
    }

    /// Whether the session is stopped at a usage limit: it is being decided about, or waits until an account frees.
    /// One that waits on a refused account is not, because no reset ends that, and neither is one that no longer runs.
    #[must_use]
    pub fn is_waiting_at_limit(&self, session_id: &str) -> bool {
        let waits = {
            let state = self.0.state();
            if state.in_flight.contains(session_id) {
                return true;
            }
            let waiting = state.waiting.get(session_id);
            waiting.is_some_and(|waiting| !waiting.refused)
        };
        waits && self.0.host.find_task_session(session_id).is_some()
    }

    /// The provider answered the session: its own agent started a tool, or a turn of it ended. Neither happens at a
    /// limit, so it no longer waits, and a decision that is under way ends without starting it again.
    pub fn note_answered(&self, session_id: &str) {
        {
            let mut state = self.0.state();
            if state.in_flight.contains(session_id) {
                state.answered_in_flight.insert(session_id.to_owned());
            }
            state.unconfirmed.shift_remove(session_id);
        }
        self.0.stop_waiting(session_id);
    }

    /// The session is gone.
    pub fn forget_session(&self, session_id: &str) {
        let mut state = self.0.state();
        state.waiting.shift_remove(session_id);
        state.unconfirmed.shift_remove(session_id);
        state.start_checked.remove(session_id);
    }

    /// The usage, the accounts or their settings changed. Goes on with the sessions that wait when an account has room
    /// again, and drops those that have no way on. That goes on whether or not the answer is waited for, which is an
    /// error when the accounts cannot be read.
    pub fn recheck(&self) -> Later<Result<(), AccountError>> {
        let inner = Arc::clone(&self.0);
        begin_at_once(&self.0.runtime, async move { inner.recheck().await })
    }
}
