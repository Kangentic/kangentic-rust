//! What toasts say about an agent's accounts: `lib/account-toasts.ts`.

use kangentic_i18n::t;
use kangentic_shared_types::{
    AgentAccountContinuationReason, AgentAccountPlanCheckResult, AgentAccountSwitchResult,
    AgentAccountSwitched, AgentAccountsAllFull, AgentAccountsFollowing,
};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;
use kangentic_ui_utils_board::format::format_session::format_duration;
use serde::Serialize;

use kangentic_ui_hooks::format::datetime::LocalTime;

const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastText {
    pub title: String,
    pub message: String,
}

fn agent_name_of(agent: &str) -> String {
    agent_display_name(Some(agent))
}

/// The agent's name, or empty for an account that is gone.
fn agent_name_or_empty(agent: Option<&str>) -> String {
    agent
        .filter(|agent| !agent.is_empty())
        .map_or_else(String::new, agent_name_of)
}

/// The title of a task, when it has one.
fn named(task_title: Option<&str>) -> Option<&str> {
    task_title.filter(|title| !title.is_empty())
}

/// A session went on with another account.
#[must_use]
pub fn describe_account_switched(
    switched: &AgentAccountSwitched,
    task_title: Option<&str>,
) -> ToastText {
    let account_name = switched
        .account_name
        .clone()
        .unwrap_or_else(|| agent_name_of(&switched.agent));
    let title = if switched.reason == AgentAccountContinuationReason::NoSubscription {
        t!("No subscription", context: "an account with no plan the agent can use")
    } else {
        t!("Switched account")
    };
    let message = match named(task_title) {
        Some(task_title) => t!(
            "\"{taskTitle}\" continues on {accountName}.",
            taskTitle = task_title,
            accountName = account_name
        ),
        None => t!(
            "A session continues on {accountName}.",
            accountName = account_name
        ),
    };
    ToastText { title, message }
}

/// A session was refused, and no other account can take it.
#[must_use]
pub fn describe_account_refused_waiting(task_title: Option<&str>) -> ToastText {
    ToastText {
        title: t!("No subscription", context: "an account with no plan the agent can use"),
        message: match named(task_title) {
            Some(task_title) => t!(
                "\"{taskTitle}\" waits until an account can take it.",
                taskTitle = task_title
            ),
            None => t!("A session waits until an account can take it."),
        },
    }
}

/// The user had an account checked again, and the agent still refuses it.
#[must_use]
pub fn describe_plan_still_refused(result: &AgentAccountPlanCheckResult) -> ToastText {
    let agent_name = agent_name_or_empty(result.agent.as_deref());
    let message = if agent_name.is_empty() {
        t!("The agent still refuses this account.")
    } else {
        let account_name = result
            .account_name
            .clone()
            .unwrap_or_else(|| agent_name.clone());
        t!(
            "{agentName} still refuses {accountName}.",
            agentName = agent_name,
            accountName = account_name
        )
    };
    ToastText {
        title: t!("Still no subscription"),
        message,
    }
}

/// The user switched to another account.
#[must_use]
pub fn describe_account_switch_result(
    result: &AgentAccountSwitchResult,
) -> (ToastVariant, ToastText) {
    let error = |title, message| (ToastVariant::Error, ToastText { title, message });
    if !result.ok {
        return error(
            t!("Couldn't switch account"),
            t!("That account can't take a session now."),
        );
    }
    if result.failed > 0.0 {
        return error(
            t!("Couldn't move every session"),
            t!(
                "{failed, plural, one {# running session could not move.} other {# running sessions could not move.}}",
                failed = result.failed.get()
            ),
        );
    }
    let agent_name = agent_name_or_empty(result.agent.as_deref());
    let account_name = result
        .account_name
        .clone()
        .unwrap_or_else(|| agent_name.clone());
    let has_moved = result.moved > 0.0;
    let message = match (result.pending > 0.0, has_moved) {
        (true, true) => t!(
            "{moved, plural, one {# session moved} other {# sessions moved}} to {accountName}, {pending} more at the next pause.",
            moved = result.moved.get(),
            accountName = account_name,
            pending = result.pending.get()
        ),
        (true, false) => t!(
            "{pending, plural, one {# working session moves} other {# working sessions move}} to {accountName} at the next pause.",
            pending = result.pending.get(),
            accountName = account_name
        ),
        (false, true) => t!(
            "{moved, plural, one {# running session} other {# running sessions}} moved to {accountName}.",
            moved = result.moved.get(),
            accountName = account_name
        ),
        (false, false) => t!(
            "New {agentName} sessions start on {accountName}.",
            agentName = agent_name,
            accountName = account_name
        ),
    };
    let title = t!("Switched account");
    (ToastVariant::Success, ToastText { title, message })
}

/// The automatic order put another account first.
#[must_use]
pub fn describe_accounts_following(following: &AgentAccountsFollowing) -> ToastText {
    let agent_name = agent_name_of(&following.agent);
    let account_name = following
        .account_name
        .clone()
        .unwrap_or_else(|| agent_name.clone());
    ToastText {
        title: t!("Switching account"),
        message: t!(
            "Running {agentName} sessions move to {accountName}.",
            agentName = agent_name,
            accountName = account_name
        ),
    }
}

/// Every account of an agent is at its limit.
#[must_use]
pub fn describe_accounts_all_full(all_full: &AgentAccountsAllFull, time: &LocalTime) -> ToastText {
    let (agent, resets_at) = match all_full {
        AgentAccountsAllFull::Limit { agent, resets_at } => (agent, *resets_at),
        AgentAccountsAllFull::NoSubscription { agent, .. } => (agent, None),
    };
    let agent_name = agent_name_of(agent);
    let resets_at_ms = resets_at.map(|seconds| seconds.get() * 1000.0);
    let message = match resets_at_ms.filter(|resets_at| *resets_at > time.now) {
        None => t!(
            "{agentName} sessions continue when the first account resets.",
            agentName = agent_name
        ),
        Some(resets_at) if resets_at - time.now < DAY_MS => t!(
            "{agentName} sessions continue in {duration}, when the first account resets.",
            agentName = agent_name,
            duration = format_duration(resets_at - time.now)
        ),
        Some(resets_at) => t!(
            "{agentName} sessions continue {resetMoment}, when the first account resets.",
            agentName = agent_name,
            resetMoment = time.format_month_day_time(resets_at)
        ),
    };
    ToastText {
        title: t!("All accounts at their limit"),
        message,
    }
}
