//! What `antigravity-adapter.ts` reads out of a hook, a terminal and a command.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js::capitalize;

use crate::js;
use crate::spawn::{ConfiguredModel, full};

const CONVERSATION_UUID: &str = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";

/// `runtime.sessionId.fromHook(hookContext)`: the conversation a hook names. A context that was cut is searched.
#[must_use]
pub fn conversation_id_from_hook(hook_context: &str) -> Option<String> {
    static CONVERSATION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(&format!(r#""conversationId"\s*:\s*"({CONVERSATION_UUID})""#), ""));
    let id = match js::parse_json(hook_context) {
        Some(context) => js::full_text(context.get("conversationId")).map(str::to_owned),
        None => CONVERSATION.group(hook_context, 1).map(str::to_owned),
    }?;
    let start = kangentic_shared_domain::js::first_units(&id, 16);
    tracing::info!("[antigravity] Captured conversation ID from hook: {start}...");
    Some(id)
}

/// `runtime.sessionId.fromOutput(data)`: the conversation agy names as it ends.
#[must_use]
pub fn conversation_id_from_output(data: &str) -> Option<String> {
    static AT_SHUTDOWN: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(&format!(r"agy\s+--conversation=({CONVERSATION_UUID})"), ""));
    static PRINTED: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(&format!(r#""conversation_id"\s*:\s*"({CONVERSATION_UUID})""#), ""));
    let id = AT_SHUTDOWN.group(data, 1).or_else(|| PRINTED.group(data, 1));
    id.map(str::to_owned)
}

/// The detector of `runtime.activity`: whether the terminal shows agy waiting at its prompt.
#[must_use]
pub fn shows_idle_prompt(data: &str) -> bool {
    static CONTROL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\x1b\[[0-9;?]*[a-zA-Z]", "g"));
    static SYSTEM_COMMAND: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\x1b\][^\x07\x1b]*[\x07\x1b]", "g"));
    static PROMPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\?\s+for shortcuts", ""));
    let clean = CONTROL.replace_all(data, "");
    PROMPT.is_match(&SYSTEM_COMMAND.replace_all(&clean, ""))
}

/// `configuredModelFromCommand(command)`: the model a command was built with, never one its prompt mentions.
#[must_use]
pub fn configured_model_from_command(command: &str) -> Option<ConfiguredModel> {
    static PROMPT_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s-(?:i|p)\s", ""));
    static MODEL_FLAG: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#, ""));
    let prompt_flag = PROMPT_FLAG
        .captures(command)
        .and_then(|found| Some(found.get(0)?.start()));
    let flags = &command[..prompt_flag.unwrap_or(command.len())];
    let found = MODEL_FLAG.captures(flags)?;
    let id = (1..=3).find_map(|group| found.get(group))?.as_str();
    Some(ConfiguredModel {
        id: id.to_owned(),
        display_name: model_display_name(id),
    })
}

/// `antigravityModelDisplayName(slug)`: `gemini-3-5-flash-high` is `Gemini 3.5 Flash (High)`.
#[must_use]
pub fn model_display_name(slug: &str) -> String {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let mut parts: Vec<String> = Vec::new();
    for part in slug.split('-').filter(|part| !part.is_empty()) {
        match parts.last_mut() {
            Some(previous) if is_number(part) && previous.split('.').all(is_number) => {
                previous.push('.');
                previous.push_str(part);
            }
            _ => parts.push(part.to_owned()),
        }
    }
    if parts.is_empty() {
        return slug.to_owned();
    }
    let effort = parts.pop_if(|last| ["high", "medium", "low"].contains(&last.as_str()));
    let effort = effort.map_or_else(String::new, |effort| format!(" ({})", capitalize(&effort)));
    let word = |part: &String| match part.as_str() {
        "gpt" => "GPT".to_owned(),
        "oss" => "OSS".to_owned(),
        size if size.starts_with(|first: char| first.is_ascii_digit()) => match size.strip_suffix('b') {
            Some(count) => format!("{count}B"),
            None => size.to_owned(),
        },
        name => capitalize(name),
    };
    let words: Vec<String> = parts.iter().map(word).collect();
    let name = match words.as_slice() {
        [gpt, oss, rest @ ..] if gpt == "GPT" && oss == "OSS" => {
            [&["GPT-OSS".to_owned()], rest].concat().join(" ")
        }
        words => words.join(" "),
    };
    name + &effort
}

/// `getInjectionSequence(spec)`
#[must_use]
pub fn injection_sequence(spec: &crate::spawn::SettingsChangeSpec) -> Vec<String> {
    let changes = [
        ("/model", spec.model.as_deref().filter(|_| spec.model_changed)),
        ("/effort", spec.effort.as_deref().filter(|_| spec.effort_changed)),
    ];
    let commands = changes
        .into_iter()
        .filter_map(|(command, value)| Some((command, full(value)?)));
    commands
        .map(|(command, value)| format!("{command} {value}"))
        .collect()
}
