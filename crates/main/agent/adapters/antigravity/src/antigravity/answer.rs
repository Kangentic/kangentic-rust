//! `answer-stream.ts`, and how `antigravity-adapter.ts` asks for a streamed answer and reads it.

use std::sync::LazyLock;

use kangentic_agent_common::agent::prompt::answer_session::AnswerStreamEvent;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{AgentCallUsage, Number};
use serde_json::{Map, Value, json};

use super::data_paths::AntigravityData;
use crate::js;
use crate::spawn::full;

static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n", ""));

fn parse(line: &str) -> Option<Map<String, Value>> {
    line.starts_with('{')
        .then(|| js::parse_object(line))
        .flatten()
}

fn is_result(record: &Map<String, Value>) -> bool {
    record.get("event").and_then(Value::as_str) == Some("result")
}

/// `antigravityAnswerEvents(line)`
#[must_use]
pub fn answer_events(line: &str) -> Vec<AnswerStreamEvent> {
    let Some(record) = parse(line) else {
        return Vec::new();
    };
    let is_step = record.get("event").and_then(Value::as_str) == Some("step_update");
    let Some(step) = record.get("step_update").filter(|_| is_step) else {
        return Vec::new();
    };
    let text = |name: &str| step.get(name).and_then(Value::as_str);
    match (text("step_type"), text("state")) {
        (Some("agent_response"), _) => full(text("text_delta"))
            .map(|text| AnswerStreamEvent::Text {
                text: text.to_owned(),
            })
            .into_iter()
            .collect(),
        (Some("tool"), Some("ACTIVE")) => text("tool_name")
            .map(|name| AnswerStreamEvent::Tool {
                name: name.to_owned(),
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// `antigravityStreamConversationId(line)`
#[must_use]
pub fn stream_conversation_id(line: &str) -> Option<String> {
    if !line.contains("conversation_id") {
        return None;
    }
    let record = parse(line)?;
    let nested = |name: &str| {
        record
            .get(name)
            .and_then(|part| part.get("conversation_id"))
    };
    let candidates = [
        record.get("conversation_id"),
        nested("step_update"),
        nested("result"),
    ];
    candidates
        .into_iter()
        .find_map(js::full_text)
        .map(str::to_owned)
}

/// `isAntigravityResultLine(line)`: the line that ends a turn.
#[must_use]
pub fn is_result_line(line: &str) -> bool {
    line.contains("\"result\"") && parse(js::trim(line)).is_some_and(|record| is_result(&record))
}

/// `antigravityUsage(value)`. `None` without both token counts.
#[must_use]
pub fn usage_of(value: Option<&Value>) -> Option<AgentCallUsage> {
    let count = |name: &str| js::number(value?.get(name)).filter(|count| *count >= 0.0);
    Some(AgentCallUsage {
        model: None,
        input_tokens: Number::new(count("input_tokens")?),
        cache_creation_input_tokens: Number::ZERO,
        cache_read_input_tokens: Number::new(count("cache_read_tokens").unwrap_or(0.0)),
        output_tokens: Number::new(count("output_tokens")?),
        cost_usd: None,
    })
}

/// `antigravityStreamUsage(stdout)`: what the last result that says so cost.
#[must_use]
pub fn stream_usage(stdout: &str) -> Option<AgentCallUsage> {
    let results = LINE_END.split(stdout).into_iter().rev().filter_map(|line| {
        let line = js::trim(line);
        let record = line.contains("\"result\"").then(|| parse(line))??;
        let nested = record.get("result").and_then(|result| result.get("usage"));
        let usage = nested
            .filter(|usage| !usage.is_null())
            .or_else(|| record.get("usage"));
        usage_of(usage.filter(|_| is_result(&record)))
    });
    results.into_iter().next()
}

/// `extractAntigravityStreamResponse(stdout)`: the last result's text, or nothing.
#[must_use]
pub fn stream_response(stdout: &str) -> String {
    let mut lines = LINE_END.split(stdout).into_iter().rev();
    let response = lines.find_map(|line| {
        let record = parse(js::trim(line)).filter(is_result)?;
        let nested = record
            .get("result")
            .and_then(|result| result.get("response"));
        let own = record.get("response").and_then(Value::as_str);
        own.or_else(|| nested.and_then(Value::as_str))
            .map(str::to_owned)
    });
    response.unwrap_or_default()
}

/// `antigravityAnswerArgs(model, effort)`
#[must_use]
pub fn answer_args(model: Option<&str>, effort: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "--mode",
        "plan",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
    ];
    args.extend(full(model).into_iter().flat_map(|model| ["--model", model]));
    args.extend(
        full(effort)
            .into_iter()
            .flat_map(|effort| ["--effort", effort]),
    );
    args.push("--print=");
    args.into_iter().map(str::to_owned).collect()
}

/// `formatAntigravityUserMessage(prompt)`
#[must_use]
pub fn user_message(prompt: &str) -> String {
    let content = json!([{ "type": "text", "text": prompt }]);
    let message = json!({ "event": "user", "message": { "role": "user", "content": content } });
    format!("{}\n", js::stringify(&message))
}

/// `removeAntigravityConversation(conversationId, place)`: a run of the app's own leaves nothing in the user's list.
pub fn remove_conversation(disk: &dyn Disk, data: &AntigravityData, conversation_id: &str) {
    static CONVERSATION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f-]{36}$", "i"));
    if !CONVERSATION.is_match(conversation_id) {
        return;
    }
    let folder = data.path(&["brain", conversation_id]);
    // What cannot be removed stays. The run it belongs to is over either way.
    let _ = disk.remove_tree(&folder);
    for (directory, ending) in [
        ("conversations", "db"),
        ("presence", "lock"),
        ("annotations", "pbtxt"),
    ] {
        // A file that stays belongs to a run that is over.
        let _ = disk.remove_file(&data.path(&[directory, &format!("{conversation_id}.{ending}")]));
    }
}
