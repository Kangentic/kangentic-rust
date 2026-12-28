//! `answer-stream.ts`: what `opencode run --format json` prints, one JSON record a line.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::answer::AnswerStreamEvent;
use serde_json::{Map, Value};

use crate::js;

fn parse(line: &str) -> Option<Map<String, Value>> {
    if !line.starts_with('{') {
        return None;
    }
    match js::parse_json(line)? {
        Value::Object(record) => Some(record),
        _ => None,
    }
}

fn kind(record: &Map<String, Value>) -> Option<&str> {
    record.get("type").and_then(Value::as_str)
}

fn part_text<'record>(record: &'record Map<String, Value>, name: &str) -> Option<&'record str> {
    js::record(record, "part").get(name).and_then(Value::as_str)
}

/// The first text that is more than white space.
fn error_message(error: &Value) -> Option<&str> {
    let messages = [
        Some(error),
        error.get("message"),
        error.get("data").and_then(|data| data.get("message")),
    ];
    let texts = messages.into_iter().flatten().filter_map(Value::as_str);
    texts.map(js::trim).find(|text| !text.is_empty())
}

/// `openCodeAnswerEvents(line)`: what the line adds to an answer that is shown while it is written.
#[must_use]
pub fn open_code_answer_events(line: &str) -> Option<AnswerStreamEvent> {
    let record = parse(line)?;
    match kind(&record)? {
        "text" => part_text(&record, "text")
            .filter(|text| !text.is_empty())
            .map(|text| AnswerStreamEvent::Text {
                text: text.to_owned(),
            }),
        "tool_use" => part_text(&record, "tool").map(|name| AnswerStreamEvent::Tool {
            name: name.to_owned(),
        }),
        _ => None,
    }
}

/// The run ended on this error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct OpenCodeRunFailure(pub String);

/// `extractOpenCodeAnswer(stdout)`: the text written after the last tool use. Text after an error means that the run
/// got past it.
///
/// # Errors
/// When the run ended on an error.
pub fn extract_open_code_answer(stdout: &str) -> Result<String, OpenCodeRunFailure> {
    static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n", ""));
    let mut since_last_tool = Vec::new();
    let mut failure: Option<String> = None;
    for record in LINE_END.split(stdout).into_iter().filter_map(parse) {
        match kind(&record) {
            Some("text") => {
                if let Some(text) = part_text(&record, "text") {
                    since_last_tool.push(text.to_owned());
                    failure = None;
                }
            }
            Some("tool_use") => since_last_tool.clear(),
            Some("error") => {
                let message = record
                    .get("error")
                    .and_then(error_message)
                    .map(str::to_owned);
                let unnamed = || "the agent reported an error".to_owned();
                failure = message.or(failure).or_else(|| Some(unnamed()));
            }
            _ => {}
        }
    }
    match failure {
        Some(message) => Err(OpenCodeRunFailure(message)),
        None => Ok(js::trim(&since_last_tool.join("\n")).to_owned()),
    }
}

/// `openCodeSessionId(line)`: the conversation every record of a run names.
#[must_use]
pub fn open_code_session_id(line: &str) -> Option<String> {
    if !line.contains("sessionID") {
        return None;
    }
    let record = parse(line)?;
    let session_id = record.get("sessionID")?.as_str()?;
    Some(session_id.to_owned())
}
