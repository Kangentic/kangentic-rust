//! Under the order Automatic, running sessions follow the first account with room when it becomes another one.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::{AgentAccount, AgentAccountOrderMode, AgentAccountsConfig, Number};
use tokio::runtime::Handle;

use crate::error::AccountError;
use crate::moves::order::top_account_with_room;
use crate::moves::session_move::MoveRequestOutcome;

/// The accounts, and what moves the sessions.
pub trait AutomaticOrderFollowerHost: Send + Sync + 'static {
    fn read_config(&self) -> AgentAccountsConfig;
    /// The agents with two accounts or more.
    ///
    /// # Errors
    /// When the accounts cannot be read.
    fn agents(&self) -> Result<Vec<String>, AnyError>;
    fn follows_order_mode(&self, agent: &str) -> bool;
    fn sessions_can_move(&self, agent: &str) -> bool;
    /// The agent's accounts in the order they run.
    ///
    /// # Errors
    /// When the accounts cannot be read.
    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError>;
    /// [`SessionAccountMover::request`](crate::moves::session_move::SessionAccountMover::request)
    ///
    /// # Errors
    /// As that one.
    fn request(
        &self,
        agent: &str,
        account_id: &str,
    ) -> Result<Later<Result<MoveRequestOutcome, AnyError>>, AnyError>;
    /// [`SessionAccountMover::cancel_following`](crate::moves::session_move::SessionAccountMover::cancel_following)
    fn cancel_following(&self, agent: &str);
    fn notify_following(&self, agent: &str, account: &AgentAccount);
    fn report_failure(&self, error: AnyError);
    fn now_seconds(&self) -> Number;
}

/// `AutomaticOrderFollower`. The app has one.
pub struct AutomaticOrderFollower {
    host: Arc<dyn AutomaticOrderFollowerHost>,
    runtime: Handle,
    /// The first account with room of each agent when it was last looked at. `None` is an agent with no room.
    last_top: Mutex<HashMap<String, Option<String>>>,
}

impl fmt::Debug for AutomaticOrderFollower {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutomaticOrderFollower")
            .finish_non_exhaustive()
    }
}

impl AutomaticOrderFollower {
    #[must_use]
    pub fn new(host: Arc<dyn AutomaticOrderFollowerHost>, runtime: Handle) -> Self {
        Self {
            host,
            runtime,
            last_top: Mutex::default(),
        }
    }

    fn last_top(&self) -> MutexGuard<'_, HashMap<String, Option<String>>> {
        self.last_top.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_automatic(&self) -> bool {
        self.host.read_config().order_mode == AgentAccountOrderMode::Automatic
    }

    /// The account was just put first by Switch to, which moves the sessions itself.
    pub fn note_top(&self, agent: &str, account_id: &str) {
        if self.is_automatic() && self.host.follows_order_mode(agent) {
            self.last_top()
                .insert(agent.to_owned(), Some(account_id.to_owned()));
        }
    }

    /// Looks who is first now, and asks for the sessions to move when that changed.
    ///
    /// # Errors
    /// When the accounts cannot be read. The agents after that one are not looked at.
    pub fn evaluate(&self) -> Result<(), AccountError> {
        let automatic = self.is_automatic();
        for agent in self.host.agents()? {
            if !automatic
                || !self.host.follows_order_mode(&agent)
                || !self.host.sessions_can_move(&agent)
            {
                let had_top = self.last_top().remove(&agent).is_some();
                if had_top {
                    self.host.cancel_following(&agent);
                }
                continue;
            }
            let ordered = self.host.ordered(&agent)?;
            let top = top_account_with_room(&ordered, self.host.now_seconds());
            let top_id = top.map(|top| top.id.clone());
            let seen = self.last_top().insert(agent.clone(), top_id.clone());
            if seen == Some(top_id) {
                continue;
            }
            let Some(top) = top.cloned() else {
                continue;
            };
            let asked = self.host.request(&agent, &top.id)?;
            let host = Arc::clone(&self.host);
            self.runtime.spawn(async move {
                match asked.await {
                    Ok(outcome) if outcome.moved + outcome.pending > 0 => {
                        host.notify_following(&agent, &top);
                    }
                    Ok(_) => {}
                    Err(error) => host.report_failure(error),
                }
            });
        }
        Ok(())
    }
}
