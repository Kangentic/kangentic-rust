//! Agent accounts and their usage windows. The types are in `kangentic_shared_types`.

use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountStatus, Number, RateLimitWindow,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Names a usage window across accounts.
#[must_use]
pub fn rate_limit_window_key(window_id: &str, account_id: Option<&str>) -> String {
    match account_id {
        Some(account_id) if !account_id.is_empty() => format!("{account_id}:{window_id}"),
        _ => window_id.to_owned(),
    }
}

/// The kind a value from outside names, or `None` for anything else.
#[must_use]
pub fn agent_account_kind(value: &Value) -> Option<AgentAccountKind> {
    value.as_str()?.parse().ok()
}

/// Whether the account needs a new sign-in.
#[must_use]
pub const fn is_signed_out_status(status: AgentAccountStatus) -> bool {
    matches!(
        status,
        AgentAccountStatus::SignedOut | AgentAccountStatus::Replaced
    )
}

/// Whether the user took the account off the list while a session still runs on it.
#[must_use]
pub fn is_hidden_account(account: &AgentAccount) -> bool {
    matches!(&account.hidden_at, Some(Some(hidden_at)) if !hidden_at.is_empty())
}

/// The account's email, or the name of its key file.
#[must_use]
pub fn account_display_name(account: &AgentAccount) -> Option<&str> {
    let key_file = account.key_file_path.as_deref();
    account
        .email
        .as_deref()
        .or_else(|| key_file?.rsplit(['\\', '/']).next())
}

/// Whether the window has not reset yet. A window with no reset time never does.
#[must_use]
pub fn is_live_rate_limit_window(window: &RateLimitWindow, now_seconds: Number) -> bool {
    window.resets_at <= 0.0 || window.resets_at > now_seconds
}

/// When the account can work again, or `None` when no window is full, or a full one has no reset time.
#[must_use]
pub fn account_frees_at(windows: &[RateLimitWindow], now_seconds: Number) -> Option<Number> {
    let full: Vec<Number> = windows
        .iter()
        .filter(|window| {
            window.used_percentage >= 100.0 && is_live_rate_limit_window(window, now_seconds)
        })
        .map(|window| window.resets_at)
        .collect();
    if full.iter().any(|resets_at| *resets_at <= 0.0) {
        return None;
    }
    full.into_iter().reduce(|latest, resets_at| {
        if resets_at > latest {
            resets_at
        } else {
            latest
        }
    })
}

/// An agent the accounts list showed last time, kept in a file so the list opens at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedAgent {
    pub agent: String,
    /// The project runs this agent somewhere its accounts do not reach.
    pub unsupported_target: bool,
}
