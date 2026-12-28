//! An agent's accounts.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Is, Number, OrUnknown, RateLimitWindow, RateLimitWindowIconKind};

string_enum! {
    pub enum AgentAccountOrderMode {
        Automatic = "automatic",
        Manual = "manual",
    }
}

/// Global (System) settings for accounts: `AppConfig.agent.accounts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountsConfig {
    /// Automatic sorts by the soonest reset and holds a Switch to pick first until it fills or is
    /// refused; a drag sets Manual.
    pub order_mode: OrUnknown<AgentAccountOrderMode>,
    /// Sessions at 100% continue on the next account in the list.
    pub auto_switch_at_limit: bool,
}

string_enum! {
    /// How an account keeps itself apart from the agent's other accounts.
    pub enum AgentAccountKind {
        Default = "default",
        Folder = "folder",
        KeyFile = "key-file",
    }
}

string_enum! {
    pub enum AgentAccountsCardKind {
        Folder = "folder",
        KeyFile = "key-file",
    }
}

string_enum! {
    /// What the last check found.
    pub enum AgentAccountStatus {
        Ok = "ok",
        SignedOut = "signed-out",
        NoSubscription = "no-subscription",
        NotFound = "not-found",
        LinkFailed = "link-failed",
        Replaced = "replaced",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccount {
    pub id: String,
    pub agent: String,
    pub kind: OrUnknown<AgentAccountKind>,
    /// The account's home for a `folder` account, null for `default` (the agent's own) and
    /// `key-file`.
    #[serde(deserialize_with = "required")]
    pub folder_path: Option<String>,
    /// The user's key file for a `key-file` account.
    #[serde(deserialize_with = "required")]
    pub key_file_path: Option<String>,
    /// The variable names the key file holds, never their values.
    pub key_names: Vec<String>,
    /// The email the CLI reports, or null when it reports none (a key-file account).
    #[serde(deserialize_with = "required")]
    pub email: Option<String>,
    /// The organization the login belongs to, as the CLI reports it.
    #[serde(deserialize_with = "required")]
    pub org_id: Option<String>,
    /// The plan name the CLI reports (`Ultra`, `Pro`), as reported.
    #[serde(deserialize_with = "required")]
    pub plan: Option<String>,
    pub status: OrUnknown<AgentAccountStatus>,
    /// 1-based place in the agent's list.
    pub position: Number,
    /// This account's prompt history could not be shared (another drive), so it stays private.
    pub history_private: bool,
    /// The last usage windows read for this account, exactly as the CLI reported them.
    #[serde(deserialize_with = "required")]
    pub last_usage: Option<Vec<RateLimitWindow>>,
    /// UTC ISO time of `lastUsage`.
    #[serde(deserialize_with = "required")]
    pub last_usage_at: Option<String>,
    /// Ids of the agent's declared usage windows this account does not have at all, as its last
    /// idle read said (a Claude plan with no 5h limit).
    pub absent_window_ids: Vec<String>,
    /// UTC ISO time the provider first refused a turn on this account for its plan (task #1278), or
    /// null.
    #[serde(deserialize_with = "required")]
    pub refused_at: Option<String>,
    /// The provider's own words for that refusal, its first sentence, when one was read.
    #[serde(deserialize_with = "required")]
    pub refusal_text: Option<String>,
    /// UTC ISO time the user removed the agent's own login (`default`) from the list (task #1347),
    /// or null.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub hidden_at: Option<Option<String>>,
    pub created_at: String,
}

/// A usage window the agent's plans have, whether or not an account has opened it yet (Claude
/// reports its 5h window only once an account has run in it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageWindowShape {
    /// Stable adapter-defined key, e.g. 'five-hour', 'seven-day'.
    pub id: String,
    /// Human-readable label, e.g. '5h session', '7d weekly'.
    pub label: String,
    /// Renderer maps this to a Lucide icon.
    pub icon_kind: OrUnknown<RateLimitWindowIconKind>,
    /// Total window length in seconds, when the provider's window has a fixed duration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_duration_seconds: Option<Number>,
}

string_enum! {
    pub enum AgentAccountOverrideSource {
        Environment = "environment",
    }
}

/// A credential in the environment that the CLI uses ahead of every account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentAccountOverride {
    /// The variable's name, never its value.
    pub variable: String,
    /// Where Kangentic found it: the environment it started from.
    pub source: AgentAccountOverrideSource,
}

/// One agent's card in Settings > Accounts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountsCard {
    pub agent: String,
    /// How this agent keeps accounts apart, or null when it cannot (the card says so).
    #[serde(deserialize_with = "required")]
    pub kind: Option<AgentAccountsCardKind>,
    /// In run order: Automatic re-sorts by reset, Manual keeps the saved order.
    pub accounts: Vec<AgentAccount>,
    /// The account new sessions start on now: the first in the list with room.
    #[serde(deserialize_with = "required")]
    pub active_account_id: Option<String>,
    /// The agent reports usage windows, so its rows draw usage lines.
    pub reports_usage: bool,
    /// The windows the agent always has, shortest first.
    pub usage_windows: Vec<AgentUsageWindowShape>,
    /// The sign-in happens on the CLI's own screen, which the user leaves when done.
    pub sign_in_is_interactive: bool,
    /// Switch to moves the agent's running sessions too.
    pub switch_moves_sessions: bool,
    pub overrides: Vec<AgentAccountOverride>,
    /// The CLI runs in WSL, where account folders are not provisioned in this release.
    pub unsupported_target: bool,
}

/// What Settings > Accounts lists (task #1202).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountsList {
    pub cards: Vec<AgentAccountsCard>,
    /// The cards come from this run's CLI check, so an empty list means no agent has accounts.
    pub checked: bool,
    /// The name each account removed from the list had, by its id (task #1248).
    pub removed_names: IndexMap<String, String>,
}

/// What starts a sign-in: a new account of `agent`, or the signed-out or `replaced` account
/// `accountId` again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum AgentAccountLoginRequest {
    Agent { agent: String },
    AccountId { account_id: String },
}

string_enum! {
    pub enum AgentAccountLoginStartFailedReason {
        Unsupported = "unsupported",
        NoCli = "no-cli",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum AgentAccountLoginStart {
    Ok {
        ok: Is<true>,
        login_id: String,
        account_id: String,
    },
    Failed {
        ok: Is<false>,
        reason: AgentAccountLoginStartFailedReason,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

/// A sign-in's terminal ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountLoginEnded {
    pub login_id: String,
    /// The account that is now signed in, or null when the sign-in did not finish.
    #[serde(deserialize_with = "required")]
    pub account: Option<AgentAccount>,
    /// The account already in the list that this sign-in turned out to be.
    #[serde(deserialize_with = "required")]
    pub duplicate_of: Option<AgentAccount>,
    pub cancelled: bool,
}

string_enum! {
    pub enum AgentAccountKeyFileResultFailedReason {
        Unsupported = "unsupported",
        Unreadable = "unreadable",
        NoKeys = "no-keys",
        Duplicate = "duplicate",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AgentAccountKeyFileResult {
    Ok {
        ok: Is<true>,
        account: AgentAccount,
    },
    Failed {
        ok: Is<false>,
        reason: AgentAccountKeyFileResultFailedReason,
    },
}

/// How a Switch to ended, once the agent's running sessions have each been looked at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountSwitchResult {
    /// The account is now #1.
    pub ok: bool,
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    /// The account as its row names it (its email, or its key file), when it has a name.
    #[serde(deserialize_with = "required")]
    pub account_name: Option<String>,
    /// Running sessions restarted on the account now: they were idle, or between two tool calls.
    pub moved: Number,
    /// Running sessions that move at their next safe point: they were mid-tool, or had a draft.
    pub pending: Number,
    /// Running sessions that could not be restarted, and stay on the account they were on.
    pub failed: Number,
}

string_enum! {
    pub enum AgentAccountPlanCheckResultOutcome {
        Answered = "answered",
        Refused = "refused",
    }
}

/// What a check turn on an account found (task #1278): Claude answered, or refused its plan again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountPlanCheckResult {
    pub outcome: AgentAccountPlanCheckResultOutcome,
    /// The account's agent, null when the account is gone.
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    /// The account as its row names it.
    #[serde(deserialize_with = "required")]
    pub account_name: Option<String>,
}

string_enum! {
    /// Why a task's session left its account: a usage limit, or the provider refusing the account's
    /// plan (task #1278).
    pub enum AgentAccountContinuationReason {
        Limit = "limit",
        NoSubscription = "no-subscription",
    }
}

/// A task's session reached its account's usage limit, or was refused, and continues on another
/// account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountSwitched {
    pub project_id: String,
    pub task_id: String,
    pub agent: String,
    /// The account it continues on, as its row names it.
    #[serde(deserialize_with = "required")]
    pub account_name: Option<String>,
    pub reason: AgentAccountContinuationReason,
}

/// A session waits where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "reason",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum AgentAccountsAllFull {
    Limit {
        agent: String,
        /// Epoch seconds of the reset that frees the first account, when one is known.
        #[serde(deserialize_with = "required")]
        resets_at: Option<Number>,
    },
    NoSubscription {
        agent: String,
        /// No reset frees a refused account.
        resets_at: (),
        project_id: String,
        task_id: String,
    },
}

/// Automatic order put another account first, and the agent's running sessions are moving to it,
/// each at its next safe point (task #1200).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountsFollowing {
    pub agent: String,
    /// The account they move to, as its row names it.
    #[serde(deserialize_with = "required")]
    pub account_name: Option<String>,
}

/// `DEFAULT_AGENT_ACCOUNTS_CONFIG` in the original.
impl Default for AgentAccountsConfig {
    fn default() -> Self {
        Self {
            order_mode: AgentAccountOrderMode::Automatic.into(),
            auto_switch_at_limit: true,
        }
    }
}
