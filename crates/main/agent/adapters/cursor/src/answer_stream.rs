//! What Cursor prints while it answers a question without a terminal.
//!
//! The original throws on a message whose content is no list, which Cursor never prints. It holds no text here.

use kangentic_agent_launch::answer::{AnswerFailed, AnswerStreamEvent};
use kangentic_shared_domain::js::{self, in_property_order};
use serde_json::Value;

use crate::json::{Record, is_true, object, parse_record, text};
use crate::text::{filled, lines};

fn parse(line: &str) -> Option<Record> {
    parse_record(line).filter(|_| line.starts_with('{'))
}

fn message_text(record: &Record) -> String {
    let content = object(record, "message").and_then(|message| message.get("content"));
    let blocks = content.and_then(Value::as_array).into_iter().flatten();
    let texts = blocks.filter_map(|block| {
        let block = block.as_object()?;
        text(block, "text").filter(|_| text(block, "type") == Some("text"))
    });
    texts.collect()
}

/// A part of a message has a time. The whole message, which repeats its parts, has none.
fn is_delta(record: &Record) -> bool {
    record.get("timestamp_ms").is_some_and(Value::is_number)
}

fn starts_tool(record: &Record) -> bool {
    text(record, "type") == Some("tool_call") && text(record, "subtype") == Some("started")
}

fn tool_name(record: &Record) -> Option<&str> {
    let call = object(record, "tool_call")?;
    let (_, call) = in_property_order(call).into_iter().next()?;
    let args = call.get("args")?;
    let given = |key| args.get(key).filter(|name| !name.is_null());
    filled(given("toolName").or_else(|| given("name"))?.as_str())
}

/// `createCursorAnswerReducer()`: one for each run.
#[derive(Debug, Default)]
pub struct CursorAnswerReducer {
    saw_delta: bool,
}

impl CursorAnswerReducer {
    pub fn read(&mut self, line: &str) -> Option<AnswerStreamEvent> {
        let record = parse(line)?;
        if text(&record, "type") == Some("assistant") {
            let is_delta = is_delta(&record);
            self.saw_delta |= is_delta;
            let text = message_text(&record);
            let is_new = is_delta || !self.saw_delta;
            return (is_new && !text.is_empty()).then_some(AnswerStreamEvent::Text { text });
        }
        let name = tool_name(&record).filter(|_| starts_tool(&record))?;
        Some(AnswerStreamEvent::Tool {
            name: name.to_owned(),
        })
    }
}

/// `extractCursorAnswer(stdout)`: the last whole message, or what was written after the last tool when the stream
/// was cut. Empty when there is neither.
///
/// # Errors
/// When Cursor says that it failed, and wrote no whole message.
pub fn extract_cursor_answer(stdout: &str) -> Result<String, AnswerFailed> {
    let (mut complete, mut since_last_tool) = (String::new(), String::new());
    let mut failure = None;
    for record in lines(stdout).filter_map(parse) {
        if text(&record, "type") == Some("assistant") {
            let text = message_text(&record);
            if is_delta(&record) {
                since_last_tool.push_str(&text);
            } else if !js::trim(&text).is_empty() {
                complete = text;
            }
        } else if starts_tool(&record) {
            since_last_tool.clear();
        } else if text(&record, "type") == Some("result") && is_true(&record, "is_error") {
            let said = filled(text(&record, "result").map(js::trim));
            failure = Some(said.unwrap_or("the agent reported an error").to_owned());
        }
    }
    let complete = js::trim(&complete);
    if !complete.is_empty() {
        return Ok(complete.to_owned());
    }
    match failure {
        Some(failure) => Err(AnswerFailed(failure)),
        None => Ok(js::trim(&since_last_tool).to_owned()),
    }
}

/// `cursorInitSessionId(line)`: the chat a run says it is, on its first line.
#[must_use]
pub fn cursor_init_session_id(line: &str) -> Option<String> {
    if !line.contains("\"init\"") {
        return None;
    }
    let record = parse(line)?;
    let is_init =
        text(&record, "type") == Some("system") && text(&record, "subtype") == Some("init");
    text(&record, "session_id")
        .filter(|_| is_init)
        .map(str::to_owned)
}
