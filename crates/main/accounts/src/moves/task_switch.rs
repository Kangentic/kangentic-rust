//! Moves one running task to the account its agent, or the user, asked for: `kangentic_switch_account`.
//!
//! The switch waits for the end of the turn, or for a bound, and then starts the session again on the account.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_domain::agent::account_display_name;
use kangentic_shared_types::{AgentAccount, AgentAccountStatus, Number};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use crate::error::AccountError;
use crate::login::identity::{filled, login_of, same_login};
use crate::moves::order::{frees_at, has_room};

/// What the caller of a switch is told.
#[derive(Debug, Clone, PartialEq)]
pub enum TaskAccountSwitchResult {
    /// The session moves at the end of its turn.
    Switched { account_name: String, agent: String },
    Refused {
        reason: SwitchRefusal,
        /// The names of the other accounts that have room.
        runnable: Vec<String>,
        /// The name of the account the session runs as.
        current: Option<String>,
    },
}

/// Why a task keeps its account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SwitchRefusal {
    /// The app has no switcher yet.
    Unavailable,
    NoSession,
    NoAccounts,
    /// The agent's conversations cannot leave their account.
    StaysOnAccount,
    UnknownAccount,
    NotSignedIn,
    NoSubscription,
    AlreadyOnAccount,
    Full {
        /// In seconds since 1970, or `None` when nothing says when.
        frees_at: Option<Number>,
    },
}

impl SwitchRefusal {
    /// The word the original gives as `reason`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::NoSession => "no-session",
            Self::NoAccounts => "no-accounts",
            Self::StaysOnAccount => "stays-on-account",
            Self::UnknownAccount => "unknown-account",
            Self::NotSignedIn => "not-signed-in",
            Self::NoSubscription => "no-subscription",
            Self::AlreadyOnAccount => "already-on-account",
            Self::Full { .. } => "full",
        }
    }
}

/// The live session of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchableSession {
    pub id: String,
    pub project_id: String,
    pub account_id: Option<String>,
}

/// The session to start again on another account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionToRestart {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
}

/// Keeps a listener in place until it is dropped. A listener may drop its own while it is being told.
pub type Listening = Box<dyn Send + Sync>;

/// The sessions and the accounts.
pub trait TaskAccountSwitchHost: Send + Sync + 'static {
    fn live_session(&self, task_id: &str) -> Option<SwitchableSession>;
    fn agent_of(&self, session_id: &str) -> Option<String>;
    /// `None` when the agent has no accounts, and false when its conversations stay on theirs.
    fn sessions_can_move(&self, agent: &str) -> Option<bool>;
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
    /// Tells `listener` the id of each session whose turn ends.
    fn on_turn_ended(&self, listener: Box<dyn Fn(&str) + Send + Sync>) -> Listening;
    fn restart_on(
        &self,
        session: SessionToRestart,
        account_id: String,
        prompt: String,
    ) -> Later<Result<bool, AnyError>>;
    fn report_failure(&self, error: AnyError);
    /// How long a switch waits for the turn to end.
    fn turn_end_bound(&self) -> Duration;
    fn now_seconds(&self) -> Number;
}

struct Pending {
    serial: u64,
    bound: AbortHandle,
    listening: Option<Listening>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.bound.abort();
    }
}

#[derive(Default)]
struct Waiting {
    last_serial: u64,
    by_task: HashMap<String, Pending>,
}

struct Inner {
    host: Arc<dyn TaskAccountSwitchHost>,
    runtime: Handle,
    waiting: Mutex<Waiting>,
}

/// One switch that waits for its moment.
struct Switch {
    serial: u64,
    session: SessionToRestart,
    account_id: String,
    account_name: String,
}

/// `createTaskAccountSwitcher`. The app has one. Dropping it cancels every switch that still waits.
pub struct TaskAccountSwitcher(Arc<Inner>);

impl fmt::Debug for TaskAccountSwitcher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskAccountSwitcher")
            .finish_non_exhaustive()
    }
}

impl Inner {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cancel_pending(&self, task_id: &str) {
        // Dropped after the lock, because it takes the listener away.
        let _cancelled = self.waiting().by_task.remove(task_id);
    }

    /// Takes the switch out if it still waits. Only one of the turn's end and the bound gets it.
    fn take(&self, switch: &Switch) -> bool {
        let taken = {
            let mut waiting = self.waiting();
            let task_id = &switch.session.task_id;
            let is_this = waiting
                .by_task
                .get(task_id)
                .is_some_and(|pending| pending.serial == switch.serial);
            is_this.then(|| waiting.by_task.remove(task_id)).flatten()
        };
        taken.is_some()
    }

    fn restart(&self, switch: &Switch) {
        if !self.take(switch) {
            return;
        }
        let live = self.host.live_session(&switch.session.task_id);
        if live.is_none_or(|live| live.id != switch.session.session_id) {
            return;
        }
        let name = &switch.account_name;
        let prompt =
            format!("Continue. This session now runs as {name}, the account you switched to.");
        let restarted =
            self.host
                .restart_on(switch.session.clone(), switch.account_id.clone(), prompt);
        let host = Arc::clone(&self.host);
        self.runtime.spawn(async move {
            if let Err(error) = restarted.await {
                host.report_failure(error);
            }
        });
    }

    fn wait(self: &Arc<Self>, session: SessionToRestart, account_id: String, account_name: String) {
        let task_id = session.task_id.clone();
        let mut waiting = self.waiting();
        waiting.last_serial += 1;
        let serial = waiting.last_serial;
        let switch = Arc::new(Switch {
            serial,
            session,
            account_id,
            account_name,
        });
        let bound = {
            let (inner, switch) = (Arc::downgrade(self), Arc::clone(&switch));
            let wait = self.host.turn_end_bound();
            self.runtime.spawn(async move {
                tokio::time::sleep(wait).await;
                if let Some(inner) = Weak::upgrade(&inner) {
                    inner.restart(&switch);
                }
            })
        };
        let replaced = waiting.by_task.insert(
            task_id.clone(),
            Pending {
                serial,
                bound: bound.abort_handle(),
                listening: None,
            },
        );
        drop(waiting);
        drop(replaced);

        let inner = Arc::downgrade(self);
        let listening = self.host.on_turn_ended(Box::new(move |session_id| {
            if session_id == switch.session.session_id
                && let Some(inner) = inner.upgrade()
            {
                inner.restart(&switch);
            }
        }));
        // A turn that ended since then took the switch already, and the listener goes with it.
        if let Some(pending) = self.waiting().by_task.get_mut(&task_id)
            && pending.serial == serial
        {
            pending.listening = Some(listening);
        }
    }

    fn switch(
        self: &Arc<Self>,
        task_id: &str,
        requested: &str,
    ) -> Result<TaskAccountSwitchResult, AccountError> {
        let refuse_early = |reason| {
            Ok(TaskAccountSwitchResult::Refused {
                reason,
                runnable: Vec::new(),
                current: None,
            })
        };
        let host = &self.host;
        let Some(live) = host.live_session(task_id) else {
            return refuse_early(SwitchRefusal::NoSession);
        };
        let movable = host
            .agent_of(&live.id)
            .filter(|agent| !agent.is_empty())
            .and_then(|agent| {
                host.sessions_can_move(&agent)
                    .map(|can_move| (agent, can_move))
            });
        let Some((agent, can_move)) = movable else {
            return refuse_early(SwitchRefusal::NoAccounts);
        };

        let accounts = host.ordered(&agent)?;
        let name_of = |account: &AgentAccount| {
            account_display_name(account)
                .unwrap_or("the agent's own login")
                .to_owned()
        };
        let listed = accounts
            .iter()
            .find(|account| Some(&account.id) == live.account_id.as_ref());
        let current_account = match (listed, filled(live.account_id.as_deref())) {
            (Some(listed), _) => Some(listed.clone()),
            (None, Some(account_id)) => host.account_by_id(account_id)?,
            (None, None) => None,
        };
        let now_seconds = host.now_seconds();
        let is_current_row = |account: &AgentAccount| {
            current_account
                .as_ref()
                .is_some_and(|current| current.id == account.id)
        };
        let refuse = |reason| {
            Ok(TaskAccountSwitchResult::Refused {
                reason,
                runnable: accounts
                    .iter()
                    .filter(|account| has_room(account, now_seconds) && !is_current_row(account))
                    .map(name_of)
                    .collect(),
                current: current_account.as_ref().map(name_of),
            })
        };
        if !can_move {
            return refuse(SwitchRefusal::StaysOnAccount);
        }

        let wanted = requested.to_lowercase();
        // The original compares an account that has no name as an empty one, so an empty request finds it.
        let named: Vec<&AgentAccount> = accounts
            .iter()
            .filter(|account| {
                account_display_name(account)
                    .unwrap_or_default()
                    .to_lowercase()
                    == wanted
            })
            .collect();
        let is_current_login = |account: &AgentAccount| {
            is_current_row(account)
                || current_account
                    .as_ref()
                    .is_some_and(|current| same_login(&login_of(current), &login_of(account)))
        };
        let find = |is_wanted: &dyn Fn(&AgentAccount) -> bool| {
            named.iter().copied().find(|account| is_wanted(account))
        };
        let is_ok = |account: &AgentAccount| account.status == AgentAccountStatus::Ok;
        let target = find(&|account| has_room(account, now_seconds) && !is_current_login(account))
            .or_else(|| find(&|account| is_ok(account) && !is_current_login(account)))
            .or_else(|| find(&is_ok))
            .or_else(|| named.first().copied());
        let Some(target) = target else {
            return refuse(SwitchRefusal::UnknownAccount);
        };
        if target.status == AgentAccountStatus::NoSubscription {
            return refuse(SwitchRefusal::NoSubscription);
        }
        if !is_ok(target) {
            return refuse(SwitchRefusal::NotSignedIn);
        }
        if is_current_login(target) {
            self.cancel_pending(task_id);
            return refuse(SwitchRefusal::AlreadyOnAccount);
        }
        if !has_room(target, now_seconds) {
            return refuse(SwitchRefusal::Full {
                frees_at: frees_at(target, now_seconds),
            });
        }

        let account_name = name_of(target);
        let session = SessionToRestart {
            session_id: live.id,
            task_id: task_id.to_owned(),
            project_id: live.project_id,
        };
        self.wait(session, target.id.clone(), account_name.clone());
        Ok(TaskAccountSwitchResult::Switched {
            account_name,
            agent,
        })
    }
}

impl TaskAccountSwitcher {
    /// Waits and restarts run on `runtime`.
    #[must_use]
    pub fn new(host: Arc<dyn TaskAccountSwitchHost>, runtime: Handle) -> Self {
        Self(Arc::new(Inner {
            host,
            runtime,
            waiting: Mutex::default(),
        }))
    }

    /// Asks for `account`, by the name the list shows, whatever its case. A later request takes the place of one
    /// that still waits.
    ///
    /// # Errors
    /// When the accounts cannot be read.
    pub fn switch_account(
        &self,
        task_id: &str,
        account: &str,
    ) -> Result<TaskAccountSwitchResult, AccountError> {
        self.0.switch(task_id, account)
    }

    /// Cancels every switch that still waits.
    pub fn dispose(&self) {
        let _cancelled = std::mem::take(&mut self.0.waiting().by_task);
    }
}

impl Drop for TaskAccountSwitcher {
    fn drop(&mut self) {
        self.dispose();
    }
}

/// `switchTaskAccount`: refuses while the app has no switcher.
///
/// # Errors
/// When the accounts cannot be read.
pub fn switch_task_account(
    switcher: Option<&TaskAccountSwitcher>,
    task_id: &str,
    account: &str,
) -> Result<TaskAccountSwitchResult, AccountError> {
    switcher.map_or_else(
        || {
            Ok(TaskAccountSwitchResult::Refused {
                reason: SwitchRefusal::Unavailable,
                runnable: Vec::new(),
                current: None,
            })
        },
        |switcher| switcher.switch_account(task_id, account),
    )
}
