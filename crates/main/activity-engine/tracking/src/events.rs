//! Reading and making session events.

use kangentic_shared_types::{EventType, IdleReason, OrUnknown, SessionEvent};

/// An event the app writes by itself, with only its time and its kind.
pub(crate) fn new_event(ts_ms: f64, event_type: EventType) -> SessionEvent {
    SessionEvent {
        ts: ts_ms.into(),
        r#type: OrUnknown::Known(event_type),
        tool: None,
        detail: None,
        tool_id: None,
        subagent_id: None,
        plan_mode: None,
        no_activity_hold: None,
        expires_after_ms: None,
        urls: None,
        urls_title: None,
        urls_missing: None,
        launches_subagent: None,
        detail_is_command: None,
        shell_output_path: None,
        wait_kind: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
    }
}

/// The event's tool, when it names one.
pub(crate) fn named_tool(event: &SessionEvent) -> Option<&str> {
    event.tool.as_deref().filter(|tool| !tool.is_empty())
}

/// The agent waits for the user to allow something, or to answer a question.
pub(crate) fn is_permission_idle(event: &SessionEvent) -> bool {
    event.r#type == EventType::Idle
        && event.detail.as_deref() == Some(IdleReason::Permission.as_str())
}
