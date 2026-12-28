//! The accounts of the agents, and a sign-in that is under way: `accounts-store.ts`.

use std::cell::Cell;

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::account_display_name;
use kangentic_shared_types::{
    AgentAccount, AgentAccountLoginEnded, AgentAccountLoginRequest, AgentAccountLoginStart,
    AgentAccountPlanCheckResult, AgentAccountPlanCheckResultOutcome, AgentAccountSwitchResult,
    AgentAccountsCard, AgentAccountsList, Number,
};
use serde::{Deserialize, Serialize};

use crate::handle::{Latest, handle, state};
use crate::window::{Answer, Toast, Window};
use crate::{Running, Shared};

/// What the accounts need besides [`Window`].
pub trait AccountsWindow: Window {
    /// `accounts.list`
    fn accounts(&self) -> Answer<AgentAccountsList>;
    /// `accounts.refreshUsage`
    fn refresh_account_usage(&self) -> Answer<()>;
    /// `accounts.startLogin`
    fn start_account_login(
        &self,
        request: &AgentAccountLoginRequest,
    ) -> Answer<AgentAccountLoginStart>;
    /// `accounts.cancelLogin`
    fn cancel_account_login(&self, login_id: &str) -> Answer<()>;
    /// `accounts.reorder`
    fn reorder_accounts(&self, agent: &str, ordered_ids: &[String]) -> Answer<()>;
    /// `accounts.switchTo`
    fn switch_account(&self, account_id: &str) -> Answer<AgentAccountSwitchResult>;
    /// `accounts.remove`
    fn remove_account(&self, account_id: &str) -> Answer<()>;
    /// `accounts.checkPlan`
    fn check_account_plan(&self, account_id: &str) -> Answer<AgentAccountPlanCheckResult>;

    /// `describeAccountSwitchResult`
    fn account_switch_toast(&self, result: &AgentAccountSwitchResult) -> Toast;
    /// `describePlanStillRefused`, as a warning.
    fn plan_still_refused_toast(&self, result: &AgentAccountPlanCheckResult) -> Toast;
}

/// A sign-in somebody started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountLoginInFlight {
    /// `None` until the main process has started it.
    pub login_id: Option<String>,
    pub account_id: Option<String>,
    pub agent: String,
    /// Tells this sign-in from one that was closed before it.
    pub attempt: u64,
}

/// The name of an account, when its agent has more than one. With only one there is nothing to tell apart.
#[must_use]
pub fn account_name_for<'cards>(
    cards: &'cards [AgentAccountsCard],
    account_id: Option<&str>,
) -> Option<&'cards str> {
    let account_id = account_id.filter(|id| !id.is_empty())?;
    let (card, account) = find_account(cards, account_id)?;
    if card.accounts.len() < 2 {
        return None;
    }
    account_display_name(account)
}

/// The name of the account an artifact was made on, also when that account was removed since.
#[must_use]
pub fn artifact_account_name_for<'accounts>(
    cards: &'accounts [AgentAccountsCard],
    removed_names: &'accounts IndexMap<String, String>,
    account_id: &str,
) -> Option<&'accounts str> {
    match find_account(cards, account_id) {
        Some((_, account)) => account_display_name(account),
        None => removed_names.get(account_id).map(String::as_str),
    }
}

fn find_account<'cards>(
    cards: &'cards [AgentAccountsCard],
    account_id: &str,
) -> Option<(&'cards AgentAccountsCard, &'cards AgentAccount)> {
    cards.iter().find_map(|card| {
        let account = card
            .accounts
            .iter()
            .find(|account| account.id == account_id)?;
        Some((card, account))
    })
}

state! {
    /// The accounts, by agent.
    AccountsState,
    /// The parts of [`AccountsState`].
    AccountsField {
        cards: Shared<Vec<AgentAccountsCard>> = Cards "cards",
        loaded: bool = Loaded "loaded",
        checked: bool = Checked "checked",
        removed_names: Shared<IndexMap<String, String>> = RemovedNames "removedNames",
        /// How many reads of the usage are under way.
        usage_reads: u32 = UsageReads "usageReads",
        login: Option<AccountLoginInFlight> = Login "login",
        login_ended: Option<Shared<AgentAccountLoginEnded>> = LoginEnded "loginEnded",
        checking_account_ids: Shared<Vec<String>> = CheckingAccountIds "checkingAccountIds",
    }
}

/// What the accounts remember besides their state.
#[derive(Default)]
struct Memory {
    lists: Latest,
    applied_list: Cell<u64>,
    logins: Latest,
}

handle! {
    /// The accounts, and what can be done with them.
    Accounts: AccountsState, AccountsField, AccountsWindow, Memory
}

impl Accounts {
    /// Reads the list. An answer that an answer to a later question overtook is dropped, and a failure leaves
    /// the list as it is.
    pub fn load_accounts(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let list = this.0.memory.lists.next();
            let Ok(answer) = this.window().accounts().await else {
                return;
            };
            let applied = &this.0.memory.applied_list;
            if list > applied.get() {
                applied.set(list);
                this.set(|state| {
                    state.cards = answer.cards.into();
                    state.checked = answer.checked;
                    state.removed_names = answer.removed_names.into();
                    state.loaded = true;
                });
            }
        })
    }

    pub fn refresh_usage(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| state.usage_reads += 1);
            // The list says for each account when its usage was read, so a failure shows there.
            drop(this.window().refresh_account_usage().await);
            this.load_accounts().await;
            this.set(|state| state.usage_reads = state.usage_reads.saturating_sub(1));
        })
    }

    /// Starts a sign-in to a new account, and tells whether it started.
    pub fn start_login(&self, agent: &str) -> Running<bool> {
        let agent = agent.to_owned();
        self.begin_login(
            AgentAccountLoginRequest::Agent {
                agent: agent.clone(),
            },
            agent,
        )
    }

    /// Starts a sign-in to an account that is signed out.
    pub fn start_login_again(&self, account: &AgentAccount) -> Running<bool> {
        let account_id = account.id.clone();
        self.begin_login(
            AgentAccountLoginRequest::AccountId { account_id },
            account.agent.clone(),
        )
    }

    fn begin_login(&self, request: AgentAccountLoginRequest, agent: String) -> Running<bool> {
        let this = self.clone();
        self.start(async move {
            let attempt = this.0.memory.logins.next();
            let mut login = AccountLoginInFlight {
                login_id: None,
                account_id: None,
                agent,
                attempt,
            };
            this.set(|state| {
                state.login = Some(login.clone());
                state.login_ended = None;
            });
            let started = this.window().start_account_login(&request).await;
            let still_open = this
                .get()
                .login
                .as_ref()
                .is_some_and(|login| login.attempt == attempt);
            let Ok(AgentAccountLoginStart::Ok {
                login_id,
                account_id,
                ..
            }) = started
            else {
                if still_open {
                    this.set(|state| state.login = None);
                }
                return false;
            };
            if still_open {
                login.login_id = Some(login_id);
                login.account_id = Some(account_id);
                this.set(|state| state.login = Some(login));
            } else {
                drop(this.window().cancel_account_login(&login_id));
            }
            true
        })
    }

    /// A sign-in ended. Its window shows how, if it is still the one that is open.
    pub fn receive_login_ended(&self, ended: AgentAccountLoginEnded) {
        self.set(|state| {
            let login_id = state
                .login
                .as_ref()
                .and_then(|login| login.login_id.as_ref());
            if login_id == Some(&ended.login_id) {
                state.login_ended = Some(ended.into());
            }
        });
        drop(self.load_accounts());
    }

    /// Closes the sign-in, and ends it when it is still under way.
    pub fn close_login(&self) {
        let state = self.get();
        let login_id = state
            .login
            .as_ref()
            .and_then(|login| login.login_id.as_deref());
        if let Some(login_id) = login_id.filter(|id| !id.is_empty() && state.login_ended.is_none())
        {
            drop(self.window().cancel_account_login(login_id));
        }
        self.set(|state| {
            state.login = None;
            state.login_ended = None;
        });
    }

    /// Puts the accounts of an agent in this order, on screen at once.
    pub fn reorder(&self, agent: &str, ordered_ids: Vec<String>) -> Running<()> {
        let (this, agent) = (self.clone(), agent.to_owned());
        self.start(async move {
            this.set(|state| {
                state.cards.change(|cards| {
                    for card in cards.iter_mut().filter(|card| card.agent == agent) {
                        let (named, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut card.accounts)
                            .into_iter()
                            .partition(|account| ordered_ids.contains(&account.id));
                        card.accounts = ordered_ids
                            .iter()
                            .filter_map(|id| {
                                named.iter().rfind(|account| account.id == *id).cloned()
                            })
                            .chain(rest)
                            .collect();
                    }
                });
            });
            // The list that is read next shows the order that was saved.
            drop(this.window().reorder_accounts(&agent, &ordered_ids).await);
            this.load_accounts().await;
        })
    }

    pub fn switch_to(&self, account_id: &str) -> Running<()> {
        let (this, account_id) = (self.clone(), account_id.to_owned());
        self.start(async move {
            let result = this.window().switch_account(&account_id).await;
            let result = result.unwrap_or(AgentAccountSwitchResult {
                ok: false,
                agent: None,
                account_name: None,
                moved: Number::ZERO,
                pending: Number::ZERO,
                failed: Number::ZERO,
            });
            this.load_accounts().await;
            let toast = this.window().account_switch_toast(&result);
            this.window().add_toast(toast);
        })
    }

    pub fn remove(&self, account_id: &str) -> Running<()> {
        let (this, account_id) = (self.clone(), account_id.to_owned());
        self.start(async move {
            if let Err(error) = this.window().remove_account(&account_id).await {
                this.window()
                    .toast_failure(t!("Couldn't remove account"), &error, None);
            }
            this.load_accounts().await;
        })
    }

    /// Asks the agent whether it still refuses the plan of an account.
    pub fn check_plan(&self, account_id: &str) -> Running<()> {
        let (this, account_id) = (self.clone(), account_id.to_owned());
        self.start(async move {
            if this.get().checking_account_ids.contains(&account_id) {
                return;
            }
            this.set(|state| {
                state
                    .checking_account_ids
                    .change(|ids| ids.push(account_id.clone()));
            });
            match this.window().check_account_plan(&account_id).await {
                Ok(result) => {
                    this.load_accounts().await;
                    if result.outcome == AgentAccountPlanCheckResultOutcome::Refused
                        && result.agent.is_some()
                    {
                        let toast = this.window().plan_still_refused_toast(&result);
                        this.window().add_toast(toast);
                    }
                }
                Err(error) => {
                    this.window()
                        .toast_failure(t!("Couldn't check account"), &error, None);
                }
            }
            this.set(|state| {
                state
                    .checking_account_ids
                    .change(|ids| ids.retain(|id| *id != account_id));
            });
        })
    }
}
