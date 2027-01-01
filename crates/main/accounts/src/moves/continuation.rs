//! Goes on with a session whose account is at its usage limit, or is refused, on the next account with room.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_config::outside::Later;
use kangentic_shared_types::{
    AgentAccount, AgentAccountContinuationReason, AgentAccountsConfig, Number,
};
use tokio::runtime::Handle;

use crate::error::AccountError;
use crate::login::identity::filled;
use crate::moves::order::{
    first_reset, has_room, is_near_full, next_account_with_room, top_account_with_room,
};
use crate::report::{AccountReports, caught_of};
use crate::service::background::begin_at_once;
use crate::words::words;

/// What a session is told when it goes on in the middle of its work.
pub const CONTINUE_PROMPT: &str = "Continue.";

words! {
    pub enum ContinuationOutcome {
        Continued = "continued",
        /// No account has room.
        Waiting = "waiting",
        /// The session stays as it is.
        Ignored = "ignored",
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
    fn read_usage_now(&self, account_id: &str) -> Later<Result<(), AnyError>>;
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
    waiting: IndexMap<String, Waiting>,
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
        self.0.state().in_flight.remove(&self.1);
    }
}

/// What an event asks for.
enum Next {
    Ignore,
    Decide(LimitedSession, Option<String>),
    DecideRefused(LimitedSession, Option<String>),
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
        let session = self.host.find_task_session(session_id);
        if let Some(session) = &session
            && self.host.is_plan_refusal(&session.agent, detail)
        {
            self.host.mark_refused(session, detail)?;
            if !self.host.can_continue(&session.agent) {
                return Ok(Next::Ignore);
            }
            return Ok(Next::DecideRefused(
                session.clone(),
                Some(self.waiting_prompt(session_id)),
            ));
        }
        if !self.host.read_config().auto_switch_at_limit {
            return Ok(Next::Ignore);
        }
        let limited = session.filter(|session| {
            self.host.can_continue(&session.agent)
                && self.host.is_usage_limit_failure(&session.agent, detail)
        });
        Ok(limited.map_or(Next::Ignore, |session| {
            Next::Decide(session, Some(self.waiting_prompt(session_id)))
        }))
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
            return Ok(Next::DecideRefused(session, prompt));
        }
        let now = self.host.now_seconds();
        if has_room(&account, now) && !is_near_full(&account, now) {
            return Ok(Next::Ignore);
        }
        let prompt = self.host.opening_prompt(&session);
        Ok(Next::Decide(session, prompt))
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
            Next::Decide(session, prompt) => self.decide(session, prompt, false),
            Next::DecideRefused(session, prompt) => self.decide(session, prompt, true),
        }
    }

    fn decide(
        self: &Arc<Self>,
        session: LimitedSession,
        prompt: Option<String>,
        refused: bool,
    ) -> Later<ContinuationOutcome> {
        // Taken before the first wait, because the mover asks who has the session.
        let Some(in_flight) = self.start(&session) else {
            return Box::pin(std::future::ready(ContinuationOutcome::Ignored));
        };
        let inner = Arc::clone(self);
        begin_at_once(&self.runtime, async move {
            let decided = if refused {
                inner.past_refusal(&session, prompt).await
            } else {
                inner.past_limit(&session, prompt).await
            };
            let outcome = decided.unwrap_or_else(|error| {
                let what = if refused {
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

    /// The account after a fresh read of its usage, when it still has room.
    async fn read_again(
        &self,
        session: &LimitedSession,
        account_id: &str,
    ) -> Result<Option<AgentAccount>, AccountError> {
        self.host.read_usage_now(account_id).await?;
        let ordered = self.host.ordered(&session.agent)?;
        let fresh = ordered.into_iter().find(|account| account.id == account_id);
        Ok(fresh.filter(|account| has_room(account, self.host.now_seconds())))
    }

    /// `decideRefused`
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
            let resumed = self.continue_on(session, own, prompt.as_deref()).await?;
            return Ok(if resumed {
                ContinuationOutcome::Continued
            } else {
                ContinuationOutcome::Ignored
            });
        }
        let mut tried = HashSet::from([session.account_id.clone()]);
        loop {
            let ordered = self.host.ordered(&session.agent)?;
            let now = self.host.now_seconds();
            let candidate = ordered
                .iter()
                .find(|account| !tried.contains(&account.id) && has_room(account, now));
            let Some(candidate) = candidate else {
                break;
            };
            tried.insert(candidate.id.clone());
            let Some(fresh) = self.read_again(session, &candidate.id).await? else {
                continue;
            };
            if !self.continue_on(session, &fresh, prompt.as_deref()).await? {
                return Ok(ContinuationOutcome::Ignored);
            }
            self.host.notify_switched(
                session,
                &fresh,
                AgentAccountContinuationReason::NoSubscription,
            );
            return Ok(ContinuationOutcome::Continued);
        }
        let already_waiting = self.wait(session, prompt, true);
        self.host.on_waiting(session);
        if !already_waiting {
            self.host.notify_refused_waiting(session);
        }
        Ok(ContinuationOutcome::Waiting)
    }

    /// Whether the session waited before.
    fn wait(&self, session: &LimitedSession, prompt: Option<String>, refused: bool) -> bool {
        let waiting = Waiting {
            session: session.clone(),
            prompt,
            refused,
        };
        let before = self
            .state()
            .waiting
            .insert(session.session_id.clone(), waiting);
        before.is_some()
    }

    /// `decide`
    async fn past_limit(
        &self,
        session: &LimitedSession,
        prompt: Option<String>,
    ) -> Result<ContinuationOutcome, AccountError> {
        let others = self.host.ordered(&session.agent)?;
        if others
            .iter()
            .all(|account| account.id == session.account_id)
        {
            return Ok(ContinuationOutcome::Ignored);
        }
        self.host.read_usage_now(&session.account_id).await?;
        let Some(own) = self.account_of(session)? else {
            return Ok(ContinuationOutcome::Ignored);
        };
        if has_room(&own, self.host.now_seconds()) {
            if !self.is_waiting(session)
                || !self.continue_on(session, &own, prompt.as_deref()).await?
            {
                return Ok(ContinuationOutcome::Ignored);
            }
            self.state().all_full_notified.remove(&session.agent);
            return Ok(ContinuationOutcome::Continued);
        }
        let mut tried = HashSet::from([own.id.clone()]);
        loop {
            let listed = self.host.ordered(&session.agent)?;
            let own_unlisted = (!listed.iter().any(|account| account.id == own.id)).then_some(&own);
            let untried: Vec<&AgentAccount> = own_unlisted
                .into_iter()
                .chain(&listed)
                .filter(|account| account.id == own.id || !tried.contains(&account.id))
                .collect();
            let Some(candidate) =
                next_account_with_room(&untried, &own.id, self.host.now_seconds())
            else {
                break;
            };
            tried.insert(candidate.id.clone());
            let Some(fresh) = self.read_again(session, &candidate.id).await? else {
                continue;
            };
            if !self.continue_on(session, &fresh, prompt.as_deref()).await? {
                return Ok(ContinuationOutcome::Ignored);
            }
            self.state().all_full_notified.remove(&session.agent);
            self.host
                .notify_switched(session, &fresh, AgentAccountContinuationReason::Limit);
            return Ok(ContinuationOutcome::Continued);
        }
        self.wait(session, prompt, false);
        self.host.on_waiting(session);
        let is_news = self.state().all_full_notified.insert(session.agent.clone());
        if is_news {
            let ordered = self.host.ordered(&session.agent)?;
            let first_free = first_reset(&ordered, self.host.now_seconds());
            self.host.notify_all_full(&session.agent, first_free);
        }
        Ok(ContinuationOutcome::Waiting)
    }

    async fn recheck(self: &Arc<Self>) -> Result<(), AccountError> {
        let waiting: Vec<Waiting> = self.state().waiting.values().cloned().collect();
        for Waiting {
            session,
            prompt,
            refused,
        } in waiting
        {
            let Some(live) = self.host.find_task_session(&session.session_id) else {
                self.state().waiting.shift_remove(&session.session_id);
                continue;
            };
            let ordered = self.host.ordered(&live.agent)?;
            if top_account_with_room(&ordered, self.host.now_seconds()).is_some() {
                self.decide(live, prompt, refused).await;
            }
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

    /// The session is gone.
    pub fn forget_session(&self, session_id: &str) {
        let mut state = self.0.state();
        state.waiting.shift_remove(session_id);
        state.start_checked.remove(session_id);
    }

    /// Goes on with the sessions that wait, when an account has room again. That goes on whether or not the
    /// answer is waited for, which is an error when the accounts cannot be read.
    pub fn recheck(&self) -> Later<Result<(), AccountError>> {
        let inner = Arc::clone(&self.0);
        begin_at_once(&self.0.runtime, async move { inner.recheck().await })
    }
}
