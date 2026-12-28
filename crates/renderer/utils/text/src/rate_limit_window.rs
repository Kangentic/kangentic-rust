//! The usage windows of an agent's plan: which are still running, which belong to an account, and how a new
//! report joins what is known.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_i18n::{t, text};
use kangentic_shared_domain::agent::rate_limit_window_key;
use kangentic_shared_types::{
    AgentUsageWindowShape, Number, RATE_LIMIT_RESET_EPSILON_SECONDS, RateLimitWindow,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::js;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitSnapshot {
    pub rate_limits: Vec<RateLimitWindow>,
    pub captured_at: Number,
    pub source_session_id: String,
}

/// A window's name in the user's language. An agent writes it in English, and one the app does not know stays
/// as it is.
#[must_use]
pub fn rate_limit_window_label(label: &str) -> String {
    static SESSION: LazyLock<Regex> = LazyLock::new(|| js::pattern("^([0-9]+)([hm]) session$"));
    static DAYS: LazyLock<Regex> = LazyLock::new(|| js::pattern("^([0-9]+)d$"));
    match label {
        "7d weekly" => return t!("7d weekly"),
        "Plan credits" => return t!("Plan credits"),
        "Usage" => return t!("Usage"),
        _ => {}
    }
    if let Some(session) = SESSION.captures(label) {
        let (count, is_hours) = (&session[1], &session[2] == "h");
        return if is_hours {
            text!("{count}h session", count = count).show()
        } else {
            text!("{count}m session", count = count).show()
        };
    }
    DAYS.captures(label).map_or_else(
        || label.to_owned(),
        |days| text!("{days}d", days = &days[1]).show(),
    )
}

/// A window with no reset time, which is 0, never expires.
#[must_use]
pub fn is_rate_limit_window_expired(window: &RateLimitWindow, now_ms: f64) -> bool {
    let resets_at = window.resets_at.get();
    resets_at > 0.0 && resets_at * 1000.0 <= now_ms
}

/// The windows that have not reset. Borrowed when that is all of them.
#[must_use]
pub fn live_rate_limit_windows(
    windows: &[RateLimitWindow],
    now_ms: f64,
) -> Cow<'_, [RateLimitWindow]> {
    let is_expired = |window: &RateLimitWindow| is_rate_limit_window_expired(window, now_ms);
    if windows.iter().any(is_expired) {
        windows
            .iter()
            .filter(|window| !is_expired(window))
            .cloned()
            .collect()
    } else {
        Cow::Borrowed(windows)
    }
}

/// The windows of one agent, with those that name no agent.
#[must_use]
pub fn rate_limit_windows_for_agent<'a>(
    windows: &'a [RateLimitWindow],
    agent: Option<&str>,
) -> Vec<&'a RateLimitWindow> {
    let agent = agent.filter(|agent| !agent.is_empty());
    let is_its = |window: &&RateLimitWindow| {
        agent.is_none() || window.agent.is_none() || window.agent.as_deref() == agent
    };
    windows.iter().filter(is_its).collect()
}

/// The windows of one account. Those that name no account fill in for the ones it has no report of, and with
/// no account each window comes once, from whichever account is first.
#[must_use]
pub fn rate_limit_windows_for_account<'a>(
    windows: &'a [RateLimitWindow],
    account_id: Option<&str>,
) -> Vec<&'a RateLimitWindow> {
    if windows.iter().all(|window| window.account_id.is_none()) {
        return windows.iter().collect();
    }
    let account_id = account_id.filter(|account_id| !account_id.is_empty());
    let is_own = |window: &RateLimitWindow| {
        account_id.is_some() && window.account_id.as_deref() == account_id
    };
    let own_ids: HashSet<&str> = windows
        .iter()
        .filter(|window| is_own(window))
        .map(|window| window.id.as_str())
        .collect();
    let mut seen = HashSet::new();
    let is_shown = |window: &&'a RateLimitWindow| {
        is_own(window)
            || ((account_id.is_none() || window.account_id.is_none())
                && !own_ids.contains(window.id.as_str())
                && seen.insert(window.id.as_str()))
    };
    windows.iter().filter(is_shown).collect()
}

/// The agent that a session's windows name, else `fallback`.
#[must_use]
pub fn session_rate_limit_agent<'a>(
    session_windows: Option<&'a [RateLimitWindow]>,
    fallback: Option<&'a str>,
) -> Option<&'a str> {
    let mut agents = session_windows
        .unwrap_or_default()
        .iter()
        .filter_map(|window| window.agent.as_deref());
    agents.next().or(fallback)
}

/// The shortest window first. One with no length goes last.
#[must_use]
pub fn rate_limit_windows_shortest_first<'a>(
    windows: impl IntoIterator<Item = &'a RateLimitWindow>,
) -> Vec<&'a RateLimitWindow> {
    let duration_of = |window: &RateLimitWindow| {
        window
            .window_duration_seconds
            .map_or(f64::INFINITY, Number::get)
    };
    let mut sorted: Vec<&RateLimitWindow> = windows.into_iter().collect();
    sorted.sort_by(|first, second| {
        duration_of(first)
            .partial_cmp(&duration_of(second))
            .unwrap_or(Ordering::Greater)
    });
    sorted
}

/// What to know after a report. `None` when it changes nothing, so `current` stays.
///
/// A window keeps the later reset, and the higher use of the same reset, because reports of sessions that ran
/// side by side come in any order.
#[must_use]
pub fn merge_rate_limit_snapshot(
    current: Option<&RateLimitSnapshot>,
    incoming: &RateLimitSnapshot,
    now_ms: f64,
) -> Option<RateLimitSnapshot> {
    let incoming_windows = live_rate_limit_windows(&incoming.rate_limits, now_ms);
    let Some(current) = current else {
        return Some(RateLimitSnapshot {
            rate_limits: incoming_windows.into_owned(),
            ..incoming.clone()
        });
    };
    let current_windows = live_rate_limit_windows(&current.rate_limits, now_ms);
    let is_pruned = matches!(current_windows, Cow::Owned(_));
    let key_of =
        |window: &RateLimitWindow| rate_limit_window_key(&window.id, window.account_id.as_deref());
    let mut incoming_by_key: IndexMap<String, &RateLimitWindow> = incoming_windows
        .iter()
        .map(|window| (key_of(window), window))
        .collect();
    let mut is_changed = false;
    let mut merged = current_windows.into_owned();
    for window in &mut merged {
        let news = incoming_by_key.shift_remove(&key_of(window));
        is_changed |= news.is_some_and(|news| merge_window(window, news));
    }
    is_changed |= !incoming_by_key.is_empty();
    merged.extend(incoming_by_key.into_values().cloned());
    if is_changed {
        return Some(RateLimitSnapshot {
            rate_limits: merged,
            ..incoming.clone()
        });
    }
    is_pruned.then(|| RateLimitSnapshot {
        rate_limits: merged,
        ..current.clone()
    })
}

/// Takes what is newer in `news` into `window`. False when nothing is.
fn merge_window(window: &mut RateLimitWindow, news: &RateLimitWindow) -> bool {
    let epsilon = RATE_LIMIT_RESET_EPSILON_SECONDS.get();
    let reset_delta = news.resets_at.get() - window.resets_at.get();
    if reset_delta > epsilon {
        *window = news.clone();
        return true;
    }
    if reset_delta < -epsilon {
        return false;
    }
    let generation_delta = news.generation_or_zero().get() - window.generation_or_zero().get();
    if generation_delta > 0.0 {
        window.used_percentage = news.used_percentage;
        window.generation = news.generation;
        return true;
    }
    let is_older = generation_delta < 0.0;
    let is_news = !is_older && news.used_percentage.get() > window.used_percentage.get();
    if is_news {
        window.used_percentage = news.used_percentage;
    }
    is_news
}

/// How much of a window's time has gone, from 0 to 100. `None` when its times are unknown.
#[must_use]
pub fn window_elapsed_percentage(
    resets_at_epoch_seconds: f64,
    window_duration_seconds: f64,
    now_ms: f64,
) -> Option<f64> {
    let is_known = |seconds: f64| seconds.is_finite() && seconds > 0.0;
    if !is_known(resets_at_epoch_seconds) || !is_known(window_duration_seconds) {
        return None;
    }
    let window_ms = window_duration_seconds * 1000.0;
    let remaining_ms = resets_at_epoch_seconds * 1000.0 - now_ms;
    Some(((1.0 - remaining_ms / window_ms) * 100.0).clamp(0.0, 100.0))
}

/// One line of an account's usage.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AccountUsageLine<'a> {
    Live {
        window: &'a RateLimitWindow,
    },
    /// The plan has the window, and the account has not used it since it reset.
    NotStarted {
        shape: &'a AgentUsageWindowShape,
    },
    /// The account's usage was never read. No shape when the agent does not say which windows it has.
    Unread {
        shape: Option<&'a AgentUsageWindowShape>,
    },
}

/// An account's lines: the windows its agent always has, in the agent's order, then the others it reported.
#[must_use]
pub fn account_usage_lines<'a>(
    usage_windows: &'a [AgentUsageWindowShape],
    live_windows: &'a [RateLimitWindow],
    has_reading: bool,
    absent_window_ids: &[String],
) -> Vec<AccountUsageLine<'a>> {
    let mut lines = Vec::new();
    if has_reading {
        for shape in usage_windows {
            let reported = live_windows.iter().find(|window| window.id == shape.id);
            if let Some(window) = reported {
                lines.push(AccountUsageLine::Live { window });
            } else if !absent_window_ids.contains(&shape.id) {
                lines.push(AccountUsageLine::NotStarted { shape });
            }
        }
        let is_extra =
            |window: &&RateLimitWindow| usage_windows.iter().all(|shape| shape.id != window.id);
        let extra = rate_limit_windows_shortest_first(live_windows.iter().filter(is_extra));
        lines.extend(
            extra
                .into_iter()
                .map(|window| AccountUsageLine::Live { window }),
        );
    } else {
        let unread = |shape| AccountUsageLine::Unread { shape: Some(shape) };
        lines.extend(usage_windows.iter().map(unread));
    }
    if lines.is_empty() {
        lines.push(AccountUsageLine::Unread { shape: None });
    }
    lines
}
