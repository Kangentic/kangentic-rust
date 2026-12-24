//! `queued-user-messages.ts`: what a person typed while Claude was busy. Claude writes it as an attachment, not as a
//! turn of the user.

use jiff::tz::TimeZone;
use kangentic_agent_claude::claude::pasted_content::unwrap_pasted_content;
use kangentic_agent_common::agent::agent_reply::is_task_notification_text;
use kangentic_agent_common::agent::cli_print::parse_json_line;
use kangentic_agent_launch::conversation::{JsonlWindowOptions, read_jsonl_window};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::{Map, Value};

pub const QUEUED_READ_MAX_BYTES: u64 = 34 * 1024 * 1024;

/// A message, and when it was sent, in milliseconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QueuedUserMessage {
    pub text: String,
    pub ts: i64,
}

/// `queuedHumanMessageOf(raw)`: the message of one line, when a person sent it. The notice of a background job has the
/// same shape, with another `commandMode`. `zone` is the computer's own, for a time that names none.
#[must_use]
pub fn queued_human_message_of(line: &Map<String, Value>, zone: &TimeZone) -> Option<QueuedUserMessage> {
    let text = |record: &Map<String, Value>, key: &str| record.get(key)?.as_str().map(str::to_owned);
    let is = |record: &Map<String, Value>, key: &str, expected: &str| {
        record.get(key).and_then(Value::as_str) == Some(expected)
    };
    let attachment = line.get("attachment")?.as_object()?;
    let origin = attachment.get("origin")?.as_object()?;
    let is_human = is(line, "type", "attachment")
        && is(attachment, "type", "queued_command")
        && is(attachment, "commandMode", "prompt")
        && is(origin, "kind", "human");
    let prompt = text(attachment, "prompt").filter(|_| is_human)?;
    if is_task_notification_text(&prompt) {
        return None;
    }
    let stamp = text(line, "timestamp").or_else(|| text(attachment, "timestamp"))?;
    Some(QueuedUserMessage {
        text: unwrap_pasted_content(&prompt),
        ts: js::parse_date(&stamp, zone)?,
    })
}

/// `readClaudeQueuedUserMessages(filePath, startByte)`: every such message from `start_byte` to the end of the file, in
/// its order. `None` when the file could not be read to its end, so nobody takes a missed message for none.
#[must_use]
pub fn read_claude_queued_user_messages(
    disk: &dyn Disk,
    path: Option<&str>,
    start_byte: u64,
    zone: &TimeZone,
) -> Option<Vec<QueuedUserMessage>> {
    let options = JsonlWindowOptions {
        start_byte: Some(start_byte),
        max_bytes: QUEUED_READ_MAX_BYTES,
        count_omitted_lines: false,
    };
    let window = read_jsonl_window(disk, path.filter(|path| !path.is_empty())?, options);
    // No bytes at all is a file that could not be opened.
    if window.total_bytes == 0 || window.end_byte < window.total_bytes {
        return None;
    }
    tracing::trace_span!("transcript:parse-queued").in_scope(|| {
        let lines = window.text.split('\n');
        let queued = lines.filter(|line| line.contains("queued_command"));
        let messages = queued.filter_map(|line| queued_human_message_of(&parse_json_line(line)?, zone));
        Some(messages.collect())
    })
}
