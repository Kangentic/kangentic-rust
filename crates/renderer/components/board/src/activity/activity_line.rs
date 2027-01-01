//! What a session does, as one line of a table.

use kangentic_i18n::t;
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{ActivityReason, ActivityState, SessionStatus, SuspendedBy};
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_utils_board::format::format_session::format_coarse_duration;

use crate::activity::activity_reason_text::format_activity_reason_text;
use crate::activity::agent_wait::{
    AgentWaitKind, agent_activity_mark, agent_wait_kind, is_stopped_reason,
};

/// In the order a table sorts them: `ACTIVITY_LINE_RANK`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ActivityLineState {
    NeedsYou,
    Working,
    Paused,
    Queued,
    Finished,
}

impl ActivityLineState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs-you",
            Self::Working => "working",
            Self::Paused => "paused",
            Self::Queued => "queued",
            Self::Finished => "finished",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityLineTone {
    Attention,
    Working,
    Faint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityLineInput {
    pub status: SessionStatus,
    pub activity: Option<ActivityState>,
    pub reason: Option<ActivityReason>,
    pub suspended_by: Option<SuspendedBy>,
    pub exited_at: Option<String>,
    pub is_command_terminal: bool,
    /// When the reason began, in milliseconds, for a tool that runs long.
    pub reason_started_at: Option<f64>,
    /// Whether it has lasted long enough to be named.
    pub reason_settled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityLineMark {
    /// A check, which is no activity mark.
    Finished,
    Mark(ActivityMarkName),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityLine {
    pub state: ActivityLineState,
    pub tone: ActivityLineTone,
    pub mark: ActivityLineMark,
    pub text: String,
    pub tip_text: String,
    /// When the wait began, for the chip that counts it.
    pub wait_since: Option<f64>,
}

fn line_state(input: &ActivityLineInput) -> ActivityLineState {
    match input.status {
        SessionStatus::Exited => return ActivityLineState::Finished,
        SessionStatus::Suspended => return ActivityLineState::Paused,
        SessionStatus::Queued => return ActivityLineState::Queued,
        SessionStatus::Running => {}
    }
    let in_own_call = matches!(
        input.reason,
        Some(ActivityReason::Idle {
            in_own_call: Some(true),
            ..
        })
    );
    if !requires_user_interaction(input.activity) || in_own_call {
        ActivityLineState::Working
    } else {
        ActivityLineState::NeedsYou
    }
}

/// The text of a wait, and of its tip.
fn wait_text(input: &ActivityLineInput, duration: Option<String>) -> (String, String) {
    if is_stopped_reason(input.reason.as_ref()) {
        let stopped = t!("Stopped", context: "Agent status");
        return (stopped.clone(), stopped);
    }
    let wait_kind = if input.is_command_terminal {
        None
    } else {
        agent_wait_kind(input.activity, input.reason.as_ref())
    };
    let (text, timed) = match wait_kind {
        Some(AgentWaitKind::Question) => (
            t!("Asking you a question"),
            duration
                .map(|duration| t!("Asking you a question for {duration}", duration = duration)),
        ),
        Some(AgentWaitKind::Approval) => (
            t!("Waiting for your approval"),
            duration.map(|duration| {
                t!(
                    "Waiting for your approval for {duration}",
                    duration = duration
                )
            }),
        ),
        Some(AgentWaitKind::Unknown) => (
            t!("Waiting on you"),
            duration.map(|duration| t!("Waiting on you for {duration}", duration = duration)),
        ),
        None => (
            t!("Idle", context: "Agent status"),
            duration.map(|duration| t!("Idle for {duration}", duration = duration)),
        ),
    };
    let tip_text = timed.unwrap_or_else(|| text.clone());
    (text, tip_text)
}

fn working_text(input: &ActivityLineInput, time: &LocalTime) -> (String, String) {
    let reason = match &input.reason {
        Some(
            reason @ (ActivityReason::Tool { .. }
            | ActivityReason::Subagent { .. }
            | ActivityReason::BackgroundShell { .. }),
        ) if input.reason_settled => reason,
        _ => {
            let text = t!("Thinking", context: "Agent status");
            return (text.clone(), text);
        }
    };
    let text = format_activity_reason_text(reason, time);
    if let ActivityReason::Tool {
        current_tool: Some(tool_name),
        ..
    } = reason
        && !tool_name.is_empty()
        && let Some(started_at) = input.reason_started_at
        && let Some(duration) = format_coarse_duration(time.now - started_at)
    {
        let tip_text = t!(
            "Running {toolName} for {duration}",
            toolName = tool_name.as_str(),
            duration = duration
        );
        return (text, tip_text);
    }
    (text.clone(), text)
}

fn needs_you_mark(input: &ActivityLineInput) -> ActivityMarkName {
    if input.is_command_terminal {
        return ActivityMarkName::TerminalIdle;
    }
    match agent_activity_mark(input.activity, input.reason.as_ref()) {
        ActivityMarkName::AgentWorking => ActivityMarkName::AgentIdle,
        mark => mark,
    }
}

fn wait_start(input: &ActivityLineInput) -> Option<f64> {
    match &input.reason {
        Some(ActivityReason::Idle { since, .. } | ActivityReason::Permission { since, .. }) => {
            Some(since.get())
        }
        _ => None,
    }
}

/// More than any time in milliseconds, so the state always decides first.
const RANK_STRIDE: f64 = 1e13;

/// Sorts what waits first, the oldest wait before the others.
#[must_use]
pub fn activity_line_sort_value(input: &ActivityLineInput) -> f64 {
    let state = line_state(input);
    let wait_since = match state {
        ActivityLineState::NeedsYou => wait_start(input),
        _ => None,
    };
    f64::from(state as u8) * RANK_STRIDE + wait_since.unwrap_or(0.0)
}

#[must_use]
pub fn activity_line(input: &ActivityLineInput, time: &LocalTime) -> ActivityLine {
    let state = line_state(input);
    let faint = |mark, text: String| ActivityLine {
        state,
        tone: ActivityLineTone::Faint,
        mark,
        tip_text: text.clone(),
        text,
        wait_since: None,
    };
    match state {
        ActivityLineState::Finished => {
            let when = match input.exited_at.as_deref() {
                Some(exited_at) if !exited_at.is_empty() => time.format_time_ago(exited_at),
                _ => String::new(),
            };
            let text = if when.is_empty() {
                t!("Finished", context: "Agent status")
            } else {
                t!("Finished {when}", when = when)
            };
            faint(ActivityLineMark::Finished, text)
        }
        ActivityLineState::Paused => {
            let text = if input.suspended_by == Some(SuspendedBy::Auto) {
                t!("Paused while idle", context: "Agent status")
            } else {
                t!("Paused", context: "Agent status")
            };
            faint(ActivityLineMark::Mark(ActivityMarkName::AgentPaused), text)
        }
        ActivityLineState::Queued => faint(
            ActivityLineMark::Mark(ActivityMarkName::AgentPaused),
            t!("Queued", context: "Agent status"),
        ),
        ActivityLineState::Working => {
            let (text, tip_text) = working_text(input, time);
            let mark = if input.is_command_terminal {
                ActivityMarkName::TerminalWorking
            } else {
                ActivityMarkName::AgentWorking
            };
            ActivityLine {
                state,
                tone: ActivityLineTone::Working,
                mark: ActivityLineMark::Mark(mark),
                text,
                tip_text,
                wait_since: None,
            }
        }
        ActivityLineState::NeedsYou => {
            let wait_since = wait_start(input);
            let duration = wait_since.and_then(|since| format_coarse_duration(time.now - since));
            let (text, tip_text) = wait_text(input, duration);
            ActivityLine {
                state,
                tone: ActivityLineTone::Attention,
                mark: ActivityLineMark::Mark(needs_you_mark(input)),
                text,
                tip_text,
                wait_since,
            }
        }
    }
}

#[must_use]
pub fn activity_line_text_class(tone: ActivityLineTone) -> &'static str {
    match tone {
        ActivityLineTone::Attention => "text-attention",
        ActivityLineTone::Working => "text-fg-tertiary",
        ActivityLineTone::Faint => "text-fg-faint",
    }
}

#[must_use]
pub fn activity_line_mark_class(tone: ActivityLineTone) -> &'static str {
    match tone {
        ActivityLineTone::Attention => "text-attention",
        ActivityLineTone::Working => "text-active",
        ActivityLineTone::Faint => "text-fg-faint",
    }
}

/// Whether its text changes with time.
#[must_use]
pub fn is_live_line(line: &ActivityLine) -> bool {
    matches!(
        line.state,
        ActivityLineState::NeedsYou | ActivityLineState::Working
    )
}
