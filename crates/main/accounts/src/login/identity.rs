//! Which login a home holds, and which row of the accounts list that login belongs to.

use kangentic_agent_launch::accounts::AccountIdentity;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentAccount, AgentAccountKind, AgentAccountStatus};
use serde::{Deserialize, Serialize};

use crate::moves::order::by_difference;

/// Who is signed in: an email, and the organization when the agent names one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginIdentity {
    pub email: Option<String>,
    pub org_id: Option<String>,
}

/// `NO_LOGIN`
pub const NO_LOGIN: LoginIdentity = LoginIdentity {
    email: None,
    org_id: None,
};

/// JavaScript's truth of a text: there, and not empty.
#[must_use]
pub fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// Whether both name one login. An organization only tells them apart when both name one.
#[must_use]
pub fn same_login(first: &LoginIdentity, second: &LoginIdentity) -> bool {
    let (Some(first_email), Some(second_email)) = (
        filled(first.email.as_deref()),
        filled(second.email.as_deref()),
    ) else {
        return false;
    };
    if first_email.to_lowercase() != second_email.to_lowercase() {
        return false;
    }
    match (
        filled(first.org_id.as_deref()),
        filled(second.org_id.as_deref()),
    ) {
        (Some(first_org), Some(second_org)) => first_org == second_org,
        _ => true,
    }
}

/// The login the list has for this account.
#[must_use]
pub fn login_of(account: &AgentAccount) -> LoginIdentity {
    LoginIdentity {
        email: account.email.clone(),
        org_id: account.org_id.clone(),
    }
}

/// The login an agent's CLI answered with.
#[must_use]
pub fn login_from_read(read: &AccountIdentity) -> LoginIdentity {
    LoginIdentity {
        email: read.email.clone(),
        org_id: read.org_id.clone().flatten(),
    }
}

/// A row whose own home still holds its login, as far as the last read knew.
fn is_live(account: &AgentAccount) -> bool {
    account.status != AgentAccountStatus::Replaced
}

/// Whether the account's login is there, with or without a plan that lets it run.
#[must_use]
pub fn is_signed_in(account: &AgentAccount) -> bool {
    account.status == AgentAccountStatus::Ok || account.status == AgentAccountStatus::NoSubscription
}

/// The first signed-in row, else the first row.
#[must_use]
pub fn prefer_signed_in<'rows>(
    rows: impl IntoIterator<Item = &'rows AgentAccount>,
) -> Option<&'rows AgentAccount> {
    let mut first = None;
    for row in rows {
        if is_signed_in(row) {
            return Some(row);
        }
        first = first.or(Some(row));
    }
    first
}

/// What a read of an account's home means for the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum IdentityDecision {
    /// The home holds the row's own login.
    Unchanged,
    /// The row had no email yet, and takes this login.
    FirstRead,
    /// The row had no email yet, and another row lists the login.
    AlreadyListed { listed_id: String },
    /// The home took a login that another row lists.
    ToListed { listed_id: String },
    /// The row was set aside already, and its home still holds the other row's login.
    StillReplaced { listed_id: String },
    /// The home took a login no row names.
    ToNew,
    /// The row takes the login over from this row.
    Merged { replaced_id: String },
}

/// Decides what the login `found` in the account's home means. `may_take_listed` lets the row take the login of
/// a listed row that is not signed in.
#[must_use]
pub fn decide_identity(
    account: &AgentAccount,
    others: &[AgentAccount],
    found: &LoginIdentity,
    may_take_listed: bool,
) -> IdentityDecision {
    let holds_found =
        |other: &&AgentAccount| other.id != account.id && same_login(&login_of(other), found);
    let live = prefer_signed_in(
        others
            .iter()
            .filter(|other| is_live(other))
            .filter(holds_found),
    );
    let taken = live.filter(|live| may_take_listed && !is_signed_in(live));
    let is_replaced = account.status == AgentAccountStatus::Replaced;

    if filled(account.email.as_deref()).is_none() {
        let Some(live) = live else {
            return IdentityDecision::FirstRead;
        };
        let listed_id = live.id.clone();
        if taken.is_some() && (account.kind == AgentAccountKind::Default || is_replaced) {
            return IdentityDecision::Merged {
                replaced_id: listed_id,
            };
        }
        return if is_replaced {
            IdentityDecision::StillReplaced { listed_id }
        } else {
            IdentityDecision::AlreadyListed { listed_id }
        };
    }
    if same_login(&login_of(account), found) {
        return IdentityDecision::Unchanged;
    }
    if let Some(taken) = taken {
        return IdentityDecision::Merged {
            replaced_id: taken.id.clone(),
        };
    }
    if let Some(live) = live {
        let listed_id = live.id.clone();
        return if is_replaced {
            IdentityDecision::StillReplaced { listed_id }
        } else {
            IdentityDecision::ToListed { listed_id }
        };
    }
    others
        .iter()
        .filter(|other| !is_live(other))
        .find(holds_found)
        .map_or(IdentityDecision::ToNew, |set_aside| {
            IdentityDecision::Merged {
                replaced_id: set_aside.id.clone(),
            }
        })
}

/// The rows to set aside when a list names one login more than once. A folder account stays before the agent's own
/// home, and an older row before a newer one.
#[must_use]
pub fn duplicate_login_rows(accounts: &[AgentAccount]) -> Vec<&AgentAccount> {
    let mut ranked: Vec<&AgentAccount> = accounts
        .iter()
        .filter(|account| is_live(account) && filled(account.email.as_deref()).is_some())
        .collect();
    ranked.sort_by(|first, second| {
        let is_default = |account: &AgentAccount| account.kind == AgentAccountKind::Default;
        is_default(first)
            .cmp(&is_default(second))
            // The original's `localeCompare`. Both are times the app wrote in one format, where the two agree.
            .then_with(|| js::compare_units(&first.created_at, &second.created_at))
            .then_with(|| by_difference(first.position, second.position))
    });
    let kept = one_row_per_login(ranked.iter().copied());
    ranked.retain(|account| !kept.iter().any(|other| std::ptr::eq(*other, *account)));
    ranked
}

/// The rows in their order, each login only the first time. A row with no email always stays.
#[must_use]
pub fn one_row_per_login<'rows>(
    ordered: impl IntoIterator<Item = &'rows AgentAccount>,
) -> Vec<&'rows AgentAccount> {
    let mut kept: Vec<&AgentAccount> = Vec::new();
    for account in ordered {
        let login = login_of(account);
        if !kept
            .iter()
            .any(|other| same_login(&login_of(other), &login))
        {
            kept.push(account);
        }
    }
    kept
}
