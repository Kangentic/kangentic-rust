//! Which account has room, and which one runs next.

use std::cmp::Ordering;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::agent::{account_frees_at, is_live_rate_limit_window};
use kangentic_shared_types::{AgentAccount, AgentAccountStatus, Number, RateLimitWindow};

use crate::login::identity::{login_of, one_row_per_login, same_login};

/// JavaScript's `left - right` as a comparison: two numbers that have no order count as equal.
pub(crate) fn by_difference(left: Number, right: Number) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

/// The agents with two accounts or more.
#[must_use]
pub fn multi_account_agents(accounts: &[AgentAccount]) -> IndexSet<String> {
    let mut per_agent: IndexMap<&str, usize> = IndexMap::new();
    for account in accounts {
        *per_agent.entry(&account.agent).or_default() += 1;
    }
    per_agent
        .into_iter()
        .filter(|(_, count)| *count >= 2)
        .map(|(agent, _)| agent.to_owned())
        .collect()
}

fn windows_of(account: &AgentAccount) -> &[RateLimitWindow] {
    account.last_usage.as_deref().unwrap_or_default()
}

fn live_windows(
    account: &AgentAccount,
    now_seconds: Number,
) -> impl Iterator<Item = &RateLimitWindow> {
    windows_of(account)
        .iter()
        .filter(move |window| is_live_rate_limit_window(window, now_seconds))
}

/// How far two reports of one window's reset can lie apart.
pub const SAME_WINDOW_SLACK_SECONDS: f64 = 10.0 * 60.0;

/// The new reading, except where it puts a full window below its limit before that window resets. A session's report is
/// the last value its agent knows, so it never lowers one. A read of our own can:
/// [`keep_full_windows_of_idle_read`].
#[must_use]
pub fn keep_full_windows(
    previous: &[RateLimitWindow],
    next: &[RateLimitWindow],
    now_seconds: Number,
) -> Vec<RateLimitWindow> {
    // A later window with the same id takes the earlier one's place, as in the original's `new Map`.
    let full_by_id: IndexMap<&str, &RateLimitWindow> = previous
        .iter()
        .filter(|window| window.used_percentage >= 100.0 && window.resets_at > now_seconds)
        .map(|window| (window.id.as_str(), window))
        .collect();
    next.iter()
        .map(|reported| match full_by_id.get(reported.id.as_str()) {
            Some(full)
                if reported.used_percentage < 100.0
                    && reported.resets_at.get()
                        <= full.resets_at.get() + SAME_WINDOW_SLACK_SECONDS =>
            {
                (*full).clone()
            }
            _ => reported.clone(),
        })
        .collect()
}

/// From this use on a window may be spent: an agent can show 99 for one that is. So such an account is read before a
/// session is trusted to it, and no read this high lowers a stored 100.
pub const NEAR_FULL_PERCENT: f64 = 95.0;

/// [`keep_full_windows`] for a read of our own, which alone can show that the provider reset an account early. It lowers
/// a full window when it is well under the limit and was fetched after the stored reading was written.
#[must_use]
pub fn keep_full_windows_of_idle_read(
    previous: &[RateLimitWindow],
    next: &[RateLimitWindow],
    stored_at_ms: Option<Number>,
    fetched_at_ms: Option<Number>,
    now_seconds: Number,
) -> Vec<RateLimitWindow> {
    let kept = keep_full_windows(previous, next, now_seconds);
    let is_newer =
        matches!((stored_at_ms, fetched_at_ms), (Some(stored), Some(fetched)) if fetched > stored);
    if !is_newer {
        return kept;
    }
    kept.into_iter()
        .zip(next)
        .map(|(kept, reported)| {
            if reported.used_percentage < NEAR_FULL_PERCENT {
                reported.clone()
            } else {
                kept
            }
        })
        .collect()
}

#[must_use]
pub fn is_near_full(account: &AgentAccount, now_seconds: Number) -> bool {
    live_windows(account, now_seconds).any(|window| window.used_percentage >= NEAR_FULL_PERCENT)
}

/// Whether a window of the stored reading is full. Before it resets, only a read of our own can lower it.
#[must_use]
pub fn has_full_window(account: &AgentAccount, now_seconds: Number) -> bool {
    live_windows(account, now_seconds).any(|window| window.used_percentage >= 100.0)
}

/// Whether a session can run on the account now.
#[must_use]
pub fn has_room(account: &AgentAccount, now_seconds: Number) -> bool {
    account.status == AgentAccountStatus::Ok && !has_full_window(account, now_seconds)
}

/// When the account's longest window resets, or `None` when its last reading does not say.
#[must_use]
pub fn ordering_reset(account: &AgentAccount, now_seconds: Number) -> Option<Number> {
    let duration_of =
        |window: &RateLimitWindow| window.window_duration_seconds.unwrap_or(Number::ZERO);
    let dated = || {
        windows_of(account)
            .iter()
            .filter(|window| window.resets_at > 0.0)
    };
    let longest = dated().map(duration_of).reduce(|longest, duration| {
        if duration > longest {
            duration
        } else {
            longest
        }
    })?;
    dated()
        .find(|window| {
            duration_of(window) == longest && is_live_rate_limit_window(window, now_seconds)
        })
        .map(|window| window.resets_at)
}

/// The accounts by their time, those with none last. The list's own order settles a tie.
fn by_soonest<'rows>(
    accounts: impl Iterator<Item = &'rows AgentAccount>,
    time_of: impl Fn(&AgentAccount) -> Option<Number>,
) -> Vec<&'rows AgentAccount> {
    let mut entries: Vec<(Option<Number>, &AgentAccount)> = accounts
        .map(|account| (time_of(account), account))
        .collect();
    entries.sort_by(|(left_time, left), (right_time, right)| {
        match (left_time, right_time) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left_time), Some(right_time)) => by_difference(*left_time, *right_time),
        }
        .then_with(|| by_difference(left.position, right.position))
    });
    entries.into_iter().map(|(_, account)| account).collect()
}

/// When a full account can work again. `None` when it is not full, or nothing says when.
#[must_use]
pub fn frees_at(account: &AgentAccount, now_seconds: Number) -> Option<Number> {
    account_frees_at(windows_of(account), now_seconds)
}

/// The order of the setting Automatic: accounts with room by their longest window's reset, then the full ones by when
/// they free, then those that cannot run.
#[must_use]
pub fn automatic_order(accounts: &[AgentAccount], now_seconds: Number) -> Vec<&AgentAccount> {
    let mut by_position: Vec<&AgentAccount> = accounts.iter().collect();
    by_position.sort_by(|left, right| by_difference(left.position, right.position));
    let first_of_login: IndexSet<&str> = one_row_per_login(
        by_position
            .iter()
            .copied()
            .filter(|account| account.status == AgentAccountStatus::Ok),
    )
    .into_iter()
    .map(|account| account.id.as_str())
    .collect();
    let (runnable, skipped): (Vec<_>, Vec<_>) = by_position
        .into_iter()
        .partition(|account| first_of_login.contains(account.id.as_str()));
    let (with_room, full): (Vec<_>, Vec<_>) = runnable
        .into_iter()
        .partition(|account| has_room(account, now_seconds));
    let mut ordered = by_soonest(with_room.into_iter(), |account| {
        ordering_reset(account, now_seconds)
    });
    ordered.extend(by_soonest(full.into_iter(), |account| {
        frees_at(account, now_seconds)
    }));
    ordered.extend(skipped);
    ordered
}

/// The account a new session starts on.
#[must_use]
pub fn top_account_with_room<'rows>(
    ordered: impl IntoIterator<Item = &'rows AgentAccount>,
    now_seconds: Number,
) -> Option<&'rows AgentAccount> {
    ordered
        .into_iter()
        .find(|account| has_room(account, now_seconds))
}

/// The accounts a session can leave its own for: those below it, then from the top, and never another row of its login.
fn other_logins_after<'list, 'rows: 'list>(
    ordered: &'list [&'rows AgentAccount],
    current_account_id: &str,
) -> impl Iterator<Item = &'rows AgentAccount> + use<'list, 'rows> {
    let index = ordered
        .iter()
        .position(|account| account.id == current_account_id);
    let (before, after) = match index {
        Some(index) => (&ordered[..index], &ordered[index + 1..]),
        None => (&ordered[..0], ordered),
    };
    let current_login = index.map(|index| login_of(ordered[index]));
    after.iter().chain(before).copied().filter(move |account| {
        !current_login
            .as_ref()
            .is_some_and(|current| same_login(current, &login_of(account)))
    })
}

/// Where a session at its limit goes on.
#[must_use]
pub fn next_account_with_room<'rows>(
    ordered: &[&'rows AgentAccount],
    current_account_id: &str,
    now_seconds: Number,
) -> Option<&'rows AgentAccount> {
    other_logins_after(ordered, current_account_id).find(|account| has_room(account, now_seconds))
}

/// The next account worth a read when none has room: one that is signed in and full by its stored reading, which an
/// early reset can have made wrong.
#[must_use]
pub fn next_full_account<'rows>(
    ordered: &[&'rows AgentAccount],
    current_account_id: &str,
    now_seconds: Number,
) -> Option<&'rows AgentAccount> {
    other_logins_after(ordered, current_account_id).find(|account| {
        account.status == AgentAccountStatus::Ok && has_full_window(account, now_seconds)
    })
}

/// The full account that frees first, and when.
#[must_use]
pub fn first_reset<'rows>(
    ordered: impl IntoIterator<Item = &'rows AgentAccount>,
    now_seconds: Number,
) -> Option<(&'rows AgentAccount, Number)> {
    ordered
        .into_iter()
        .filter(|account| account.status == AgentAccountStatus::Ok)
        .filter_map(|account| Some((account, frees_at(account, now_seconds)?)))
        .reduce(|best, next| if next.1 < best.1 { next } else { best })
}
