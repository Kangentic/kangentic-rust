//! The toast that says an agent waits for the user, and when it says nothing.

use kangentic_i18n::{Text, msg, text};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{ActivityReason, ActivityState};
use kangentic_ui_utils_board::open::ToastVariant;
use serde::Serialize;

use kangentic_ui_utils_text::open::{AgentWaitKind, AgentWaitKindOf};

/// One change of an agent's activity.
#[derive(Debug, Clone, Copy)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct IdleToastInput<'a> {
    pub state: ActivityState,
    pub previous_state: Option<ActivityState>,
    /// The user's setting.
    pub enabled: bool,
    pub is_current_project: bool,
    pub transient: bool,
    /// Whether the user has the task open.
    pub owned_by_detail_surface: bool,
    pub task_title: Option<&'a str>,
    pub session_id_short: &'a str,
    /// See [`ends_own_call_turn`].
    pub ends_own_call: bool,
    pub reason: Option<&'a ActivityReason>,
    pub in_running_workflow: bool,
}

/// Whether the turn that ended was one the agent called for itself.
#[must_use]
pub const fn ends_own_call_turn(reason: Option<&ActivityReason>) -> bool {
    let Some(ActivityReason::Idle { in_own_call, .. }) = reason else {
        return false;
    };
    matches!(in_own_call, Some(true))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdleToast {
    pub title: String,
    pub message: String,
    pub variant: ToastVariant,
    /// Whether the toast can open its task.
    pub has_task: bool,
}

/// The toast for a change, or `None` when the user knows already or need not.
#[must_use]
pub fn resolve_idle_toast(
    input: &IdleToastInput<'_>,
    wait_kind_of: AgentWaitKindOf,
) -> Option<IdleToast> {
    let is_quiet = !input.enabled
        || input.ends_own_call
        || (input.state == ActivityState::Idle && input.in_running_workflow)
        || !requires_user_interaction(Some(input.state))
        || requires_user_interaction(input.previous_state)
        || !input.is_current_project
        || input.transient
        || input.owned_by_detail_surface;
    if is_quiet {
        return None;
    }
    let wait_kind = wait_kind_of(Some(input.state), input.reason);
    let title = match wait_kind {
        Some(AgentWaitKind::Question) => msg!("Agent has a question"),
        Some(AgentWaitKind::Approval) => msg!("Agent needs your approval"),
        Some(AgentWaitKind::Unknown) => msg!("Agent needs your input"),
        None => msg!("Agent finished"),
    };
    Some(IdleToast {
        title: title.show(),
        message: message(input, wait_kind).show(),
        variant: wait_kind.map_or(ToastVariant::Info, |_| ToastVariant::Warning),
        has_task: input.task_title.is_some(),
    })
}

fn message(input: &IdleToastInput<'_>, wait_kind: Option<AgentWaitKind>) -> Text {
    let session = input.session_id_short;
    match (wait_kind, input.task_title) {
        (Some(AgentWaitKind::Question), Some(title)) => {
            text!(
                "\"{taskTitle}\" is asking you a question.",
                taskTitle = title
            )
        }
        (Some(AgentWaitKind::Question), None) => {
            text!(
                "{sessionIdShort} is asking you a question.",
                sessionIdShort = session
            )
        }
        (Some(AgentWaitKind::Approval), Some(title)) => {
            text!(
                "\"{taskTitle}\" is waiting for your approval.",
                taskTitle = title
            )
        }
        (Some(AgentWaitKind::Approval), None) => {
            text!(
                "{sessionIdShort} is waiting for your approval.",
                sessionIdShort = session
            )
        }
        (_, Some(title)) => text!("\"{taskTitle}\" is waiting on you.", taskTitle = title),
        (_, None) => text!(
            "{sessionIdShort} is waiting on you.",
            sessionIdShort = session
        ),
    }
}
