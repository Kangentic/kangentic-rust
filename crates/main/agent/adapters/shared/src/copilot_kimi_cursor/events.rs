//! What a session did.

use kangentic_shared_types::{EventType, Number, SessionEvent};

/// An event that tells nothing but its kind.
pub fn event(ts: Number, kind: EventType) -> SessionEvent {
    SessionEvent {
        ts,
        r#type: kind.into(),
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
