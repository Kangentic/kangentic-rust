//! Which mark stands for what an agent does or waits for.

use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_types::{
    ActivityReason, ActivityState, Number, OrUnknown, PermissionWaitKind, SessionDisplayState,
};
use kangentic_ui_common::marks::ActivityMarkName;

pub use kangentic_ui_helpers_text::open::AgentWaitKind;

fn wait_mark(kind: AgentWaitKind) -> ActivityMarkName {
    match kind {
        AgentWaitKind::Approval => ActivityMarkName::AgentApproval,
        AgentWaitKind::Question | AgentWaitKind::Unknown => ActivityMarkName::AgentQuestion,
    }
}

fn known_wait(kind: Option<&OrUnknown<PermissionWaitKind>>) -> AgentWaitKind {
    match kind.and_then(OrUnknown::known) {
        Some(PermissionWaitKind::Question) => AgentWaitKind::Question,
        Some(PermissionWaitKind::Approval) => AgentWaitKind::Approval,
        None => AgentWaitKind::Unknown,
    }
}

/// What an open wait is for, or `None` when there is none. The state decides that, so a reason that comes
/// late still shows a wait.
#[must_use]
pub fn agent_wait_kind(
    activity: Option<ActivityState>,
    reason: Option<&ActivityReason>,
) -> Option<AgentWaitKind> {
    if activity != Some(ActivityState::Permission) {
        return None;
    }
    Some(match reason {
        Some(ActivityReason::Permission { wait_kind, .. }) => known_wait(wait_kind.as_ref()),
        _ => AgentWaitKind::Unknown,
    })
}

/// Whether the board has stopped on a turn that ended.
#[must_use]
pub fn is_stopped_reason(reason: Option<&ActivityReason>) -> bool {
    matches!(
        reason,
        Some(ActivityReason::Idle {
            stopped: Some(true),
            ..
        })
    )
}

#[must_use]
pub fn agent_activity_mark(
    activity: Option<ActivityState>,
    reason: Option<&ActivityReason>,
) -> ActivityMarkName {
    if is_active(activity) {
        return ActivityMarkName::AgentWorking;
    }
    if let Some(kind) = agent_wait_kind(activity, reason) {
        return wait_mark(kind);
    }
    if is_stopped_reason(reason) {
        ActivityMarkName::AgentStopped
    } else {
        ActivityMarkName::AgentIdle
    }
}

/// The mark before a task's title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleRowMark {
    pub mark: ActivityMarkName,
    pub is_thinking: bool,
    pub is_idle: bool,
    pub tone_class: &'static str,
}

#[must_use]
pub fn title_row_mark(
    display_state: &SessionDisplayState,
    reason: Option<&ActivityReason>,
    design_agent_works: bool,
) -> TitleRowMark {
    let activity = match display_state {
        SessionDisplayState::Running { activity, .. } => Some(*activity),
        _ if design_agent_works => {
            return TitleRowMark {
                mark: ActivityMarkName::AgentWorking,
                is_thinking: true,
                is_idle: false,
                tone_class: "text-active",
            };
        }
        _ => None,
    };
    let is_thinking = activity.is_some() && is_active(activity);
    TitleRowMark {
        mark: agent_activity_mark(activity, reason),
        is_thinking,
        is_idle: activity.is_some() && requires_user_interaction(activity),
        tone_class: if is_thinking {
            "text-active"
        } else {
            "text-attention"
        },
    }
}

/// Whether the board shows that a workflow has stopped at this task. An agent that runs says more.
#[must_use]
pub fn is_stall_flagged(display_state: &SessionDisplayState, stalled: bool) -> bool {
    stalled && !matches!(display_state, SessionDisplayState::Running { .. })
}

/// The mark on a card's title, and why it is there.
#[derive(Debug, Clone, PartialEq)]
pub struct CardTitleMark {
    pub shown: bool,
    pub mark: ActivityMarkName,
    pub reason: Option<ActivityReason>,
}

#[must_use]
pub fn card_title_mark(
    display_state: &SessionDisplayState,
    stalled: bool,
    session_mark: CardTitleMark,
) -> CardTitleMark {
    if session_mark.shown || !is_stall_flagged(display_state, stalled) {
        return session_mark;
    }
    CardTitleMark {
        shown: true,
        mark: ActivityMarkName::AgentStopped,
        reason: Some(ActivityReason::Idle {
            since: Number::ZERO,
            in_own_call: None,
            stopped: Some(true),
        }),
    }
}

/// The mark of a wait for a person, from the `waitKind` of its reason.
#[must_use]
pub fn wait_mark_for_reason(wait_kind: Option<&OrUnknown<PermissionWaitKind>>) -> ActivityMarkName {
    wait_mark(known_wait(wait_kind))
}
