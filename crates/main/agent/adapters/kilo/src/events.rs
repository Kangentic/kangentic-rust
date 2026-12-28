//! `event-parser.ts`: the lines the activity plugin writes while Kilo runs it.
//!
//! The plugin adds three fields only this reader takes: the agent a prompt went to, and which question was asked and
//! how it was answered. Kilo asks "Ready to implement?" after a plan, and the answer is the plan's approval.

use kangentic_shared_types::{
    AgentTool, EventType, IdleReason, PermissionWaitKind, SessionEvent, SessionStartReport,
};
use serde_json::{Value, json};

use super::session_id::is_kilo_session_id;
use crate::json_object;

pub const KILO_PLAN_FOLLOWUP_QUESTION_KEY: &str = "plan.followup.question";
/// The answers that start the work.
const PLAN_IMPLEMENT_ANSWER_KEYS: [&str; 2] = [
    "plan.followup.answer.continue",
    "plan.followup.answer.newSession",
];

/// `parseKiloEvent(line)`. The plugin cuts long texts, so a line can hold half an emoji, which becomes U+FFFD. The
/// original hands any object on. Here a line without a time or a kind is no event, and a key the app does not know goes.
#[must_use]
pub fn parse_kilo_event(line: &str) -> Option<SessionEvent> {
    let mut record = json_object(line)?;
    let mut take = |name: &str| match record.shift_remove(name) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    };
    let (agent, question_key, answer_key) = (take("agent"), take("questionKey"), take("answerKey"));
    let event: SessionEvent = serde_json::from_value(Value::Object(record)).ok()?;
    if let Some(agent) =
        agent.filter(|agent| !agent.is_empty() && event.r#type == EventType::Prompt)
    {
        return Some(SessionEvent {
            plan_mode: Some(agent == "plan"),
            ..event
        });
    }
    if question_key.as_deref() != Some(KILO_PLAN_FOLLOWUP_QUESTION_KEY) {
        return Some(event);
    }
    let detail = event.detail.as_deref();
    if event.r#type == EventType::Idle && detail == Some(IdleReason::Permission.as_str()) {
        return Some(SessionEvent {
            wait_kind: Some(PermissionWaitKind::Approval.into()),
            ..event
        });
    }
    let is_reply = event.r#type == EventType::Notification && detail == Some("question.replied");
    let implement =
        answer_key.filter(|key| is_reply && PLAN_IMPLEMENT_ANSWER_KEYS.contains(&key.as_str()));
    match implement {
        // The event of a plan that was approved.
        Some(answer_key) => serde_json::from_value(json!({
            "ts": event.ts,
            "type": EventType::ToolEnd,
            "tool": AgentTool::ExitPlanMode,
            "detail": answer_key,
        }))
        .ok(),
        None => Some(event),
    }
}

/// `parseKiloSessionStart(hookContext)`
#[must_use]
pub fn parse_kilo_session_start(hook_context: &str) -> Option<SessionStartReport> {
    let payload = json_object(hook_context)?;
    let session_id = payload.get("sessionID")?.as_str()?;
    is_kilo_session_id(session_id).then(|| SessionStartReport {
        agent_session_id: session_id.to_owned(),
        moves_conversation: true,
        in_background_session: false,
        transcript_path: None,
    })
}
