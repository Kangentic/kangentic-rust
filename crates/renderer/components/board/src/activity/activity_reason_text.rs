//! Why an agent works or waits, in words.

use kangentic_i18n::t;
use kangentic_shared_types::{ActivityReason, OrUnknown, PermissionWaitKind};
use kangentic_ui_hooks::format::datetime::LocalTime;

/// `time` is when it is read, so the time of a wait counts to there.
#[must_use]
pub fn format_activity_reason_text(reason: &ActivityReason, time: &LocalTime) -> String {
    match reason {
        ActivityReason::Idle {
            stopped: Some(true),
            ..
        } => t!("Stopped", context: "Agent status"),
        ActivityReason::Idle { since, .. } => {
            t!(
                "Idle for {duration}",
                duration = time.format_duration_between(*since, time.now)
            )
        }
        ActivityReason::Permission { since, wait_kind } => {
            let duration = time.format_duration_between(*since, time.now);
            match wait_kind.as_ref().and_then(OrUnknown::known) {
                Some(PermissionWaitKind::Question) => {
                    t!("Asking you a question for {duration}", duration = duration)
                }
                Some(PermissionWaitKind::Approval) => {
                    t!(
                        "Waiting for your approval for {duration}",
                        duration = duration
                    )
                }
                None => t!("Waiting on you for {duration}", duration = duration),
            }
        }
        ActivityReason::Tool {
            pending_count,
            current_tool,
        } => match current_tool.as_deref() {
            Some(tool_name) if !tool_name.is_empty() => {
                t!("Running {toolName}", toolName = tool_name)
            }
            _ => t!(
                "{count, plural, one {# tool in flight} other {# tools in flight}}",
                count = pending_count.get()
            ),
        },
        ActivityReason::Subagent { depth } => {
            t!(
                "{count, plural, one {# subagent active} other {# subagents active}}",
                count = depth.get()
            )
        }
        ActivityReason::BackgroundShell { count, ids } if ids.is_empty() => {
            t!(
                "{count, plural, one {# background shell} other {# background shells}}",
                count = count.get()
            )
        }
        ActivityReason::BackgroundShell { count, ids } => t!(
            "{count, plural, one {# background shell ({shellIds})} other {# background shells ({shellIds})}}",
            count = count.get(),
            shellIds = ids.join(", "),
        ),
        ActivityReason::TurnActive => t!("Thinking", context: "Agent status"),
    }
}
