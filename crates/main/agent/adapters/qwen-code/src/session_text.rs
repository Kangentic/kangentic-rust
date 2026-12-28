//! `status-parser.ts`, `startup-failure.ts`, and what `qwen-adapter.ts` reads out of a hook, a terminal and a
//! command.

use std::sync::LazyLock;

/// `QwenStatusParser.parseEvent(line)`. A line that is no event is `None`, where the original gives any JSON.
pub use kangentic_agent_common::agent::hook_utils::parse_bridge_event_line as parse_event;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::identify_login_failure;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{SessionStartReport, SessionUsage};
use serde_json::Value;

use crate::js;
use crate::spawn::{ConfiguredModel, IdentifyRejectedHomeSettings, SettingsChangeSpec, full};
use crate::terminal_text::{model_flag_value, without_control_codes};

const SESSION_UUID: &str = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
/// The starts after which the terminal goes on in another conversation.
const MOVING_SOURCES: [&str; 4] = ["resume", "clear", "compact", "branch"];

/// `QwenStatusParser.parseStatus(raw)`: Qwen has no status line. Its usage is in the conversation's file.
#[must_use]
pub const fn parse_status(_raw: &str) -> Option<SessionUsage> {
    None
}

/// `QwenStatusParser.parseSessionStart(hookContext)`
#[must_use]
pub fn parse_session_start(hook_context: &str) -> Option<SessionStartReport> {
    let payload = js::parse_object(hook_context)?;
    // A subagent starts no conversation of the terminal's.
    if js::full_text(payload.get("agent_id")).is_some() {
        return None;
    }
    let id = js::full_text(payload.get("session_id"))?;
    if id.contains(['/', '\\']) || id.contains("..") {
        return None;
    }
    let source = payload.get("source").and_then(Value::as_str);
    Some(SessionStartReport {
        agent_session_id: id.to_owned(),
        moves_conversation: source.is_some_and(|source| MOVING_SOURCES.contains(&source)),
        in_background_session: false,
        transcript_path: None,
    })
}

/// `runtime.sessionId.fromHook(hookContext)`
#[must_use]
pub fn session_id_from_hook(hook_context: &str) -> Option<String> {
    let Some(context) = js::parse_json(hook_context) else {
        tracing::warn!("[qwen] Failed to parse SessionStart hookContext");
        return None;
    };
    let Value::Object(context) = context else {
        tracing::warn!("[qwen] SessionStart hookContext was not a JSON object");
        return None;
    };
    let named = context.get("session_id").filter(|id| !id.is_null());
    let Some(id) = js::full_text(named.or_else(|| context.get("sessionId"))) else {
        let keys = js::in_property_order(&context).into_iter();
        let keys: Vec<&str> = keys.map(|(key, _)| key.as_str()).collect();
        let keys = keys.join(", ");
        tracing::warn!("[qwen] SessionStart hookContext missing session_id. Keys: {keys}");
        return None;
    };
    let start = kangentic_shared_domain::js::first_units(id, 16);
    tracing::info!("[qwen] Captured session ID from hook: {start}...");
    Some(id.to_owned())
}

/// `runtime.sessionId.fromOutput(data)`: the conversation Qwen names as it ends, or in its header.
#[must_use]
pub fn session_id_from_output(data: &str) -> Option<String> {
    static RESUME: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            &format!(r"(?:qwen|gemini)\s+--resume\s+'?({SESSION_UUID})'?"),
            "",
        )
    });
    static HEADER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(&format!(r"Session ID:\s+({SESSION_UUID})"), ""));
    let id = RESUME.group(data, 1).or_else(|| HEADER.group(data, 1));
    id.map(str::to_owned)
}

/// The detector of `runtime.activity`: whether the terminal shows the lower edge of the prompt's box.
#[must_use]
pub fn shows_idle_prompt(data: &str) -> bool {
    static PROMPT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new("\u{2570}\u{2500}+\u{256f}|I'm ready\\.", ""));
    PROMPT.is_match(&without_control_codes(data))
}

/// `configuredModelFromCommand(command)`: the model a command was built with, never one its prompt mentions.
#[must_use]
pub fn configured_model_from_command(command: &str) -> Option<ConfiguredModel> {
    let id = js::trim(model_flag_value(command)?);
    full(Some(id)).map(|id| ConfiguredModel {
        id: id.to_owned(),
        display_name: id.to_owned(),
    })
}

/// `getInjectionSequence(spec)`: Qwen has no command for the effort.
#[must_use]
pub fn injection_sequence(spec: &SettingsChangeSpec) -> Vec<String> {
    let model = full(spec.model.as_deref()).filter(|_| spec.model_changed);
    model
        .map(|model| format!("/model {model}"))
        .into_iter()
        .collect()
}

/// `identifyQwenUserSetupFailure(finalOutput)`
#[must_use]
pub fn identify_user_setup_failure(
    final_output: &str,
    home_settings: &str,
    identify_rejected_home_settings: &IdentifyRejectedHomeSettings,
) -> Option<UserSetupMatch> {
    static LOGIN_SENTENCES: LazyLock<[JsRegex; 4]> = LazyLock::new(|| {
        [
            r"^No auth type is selected\. Please configure an auth type \(e\.g\. via settings or `--auth-type`\) before running in non-interactive mode\.$",
            r"^Missing API key for OpenAI-compatible auth\. Set the \S+ environment variable\.$",
            r"^Qwen OAuth credentials expired\. Please use \/auth to re-authenticate with qwen-oauth\.$",
            r"^Refresh token expired or invalid\. Please use '\/auth' to re-authenticate\.$",
        ]
        .map(|sentence| JsRegex::new(sentence, ""))
    });
    identify_login_failure(final_output, |line| {
        LOGIN_SENTENCES
            .iter()
            .any(|sentence| sentence.is_match(line))
    })
    .or_else(|| identify_rejected_home_settings(final_output, home_settings))
}
