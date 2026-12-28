//! `answer-permission-prompt`: the keys that answer a question of an agent.

use kangentic_automations::app::Failure;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::wire::payloads::{
    AnswerPermissionPromptResponse, CapabilityRequestPayload, parse_capability_request_payload,
};
use kangentic_shared_domain::js::{first_units, length, round, stringify};
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_types::Number;
use serde_json::Value;

use super::permission_prompt_id::{awaited_tool_id, permission_prompt_id};
use super::session_refusals::{not_accepting_input, unknown_session};
use crate::app::PhoneApp;
use crate::capability_router::Answer;

/// How many keys the log shows.
const LOGGED_KEYS: usize = 16;

fn printable_keys(keystrokes: &str) -> String {
    let shown = stringify(&first_units(keystrokes, LOGGED_KEYS).into());
    match length(keystrokes).checked_sub(LOGGED_KEYS) {
        None | Some(0) => shown,
        Some(more) => format!("{shown} (+{more})"),
    }
}

/// What the log says, so a prompt that was answered wrongly can be looked into.
fn describe_answered_prompt(
    app: &PhoneApp,
    session_id: &str,
    awaited: &str,
    keystrokes: &str,
) -> String {
    let now = app.timers.now_ms();
    let seconds_since = |then: f64| Number::from(round((now - then) / 1000.0));
    let call = app.sessions.open_tool_call(session_id, awaited);
    let since = call.as_ref().map(|call| call.since.get());
    let open_for = since.map_or_else(String::new, |since| {
        format!(", open {} s", seconds_since(since))
    });
    let typed_at = app.sessions.last_user_input_at(session_id);
    let typed_since = match (since, typed_at) {
        (Some(since), Some(typed_at)) if typed_at > since => format!(
            "; someone typed into the session {} s ago, after the call began",
            seconds_since(typed_at)
        ),
        _ => String::new(),
    };
    format!(
        "[mobile-bridge] Phone answered the {} prompt for session {} (tool {}{open_for}): keys {}{typed_since}",
        call.as_ref().map_or("permission", |call| &call.tool),
        first_units(session_id, 8),
        first_units(awaited, 12),
        printable_keys(keystrokes),
    )
}

/// # Errors
/// When the payload is bad.
pub fn answer_permission_prompt(app: &PhoneApp, payload: &Value) -> Result<Answer, Failure> {
    let payload =
        parse_capability_request_payload(CapabilityVerb::AnswerPermissionPrompt, payload)?;
    let CapabilityRequestPayload::AnswerPermissionPrompt(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let session_id = &request.session_id;
    let session = app.sessions.session(session_id);
    let Some(session) = session.filter(|session| !is_shell_pane_session(session)) else {
        return Ok(unknown_session(session_id));
    };
    if !app.sessions.is_writable(session_id) {
        return Ok(not_accepting_input(&session));
    }
    let Some(awaited) = awaited_tool_id(&*app.sessions, session_id) else {
        return Ok(Answer::refused(
            "No permission prompt is currently outstanding for this session",
        ));
    };
    if permission_prompt_id(session_id, &awaited) != request.prompt_id {
        return Ok(Answer::refused(
            "promptId does not match the currently outstanding prompt (stale or already answered)",
        ));
    }
    tracing::info!(
        "{}",
        describe_answered_prompt(app, session_id, &awaited, &request.keystrokes)
    );
    app.sessions.write(session_id, &request.keystrokes);
    Answer::done(&AnswerPermissionPromptResponse { answered: true })
}
