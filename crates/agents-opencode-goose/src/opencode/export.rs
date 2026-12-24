//! `export-reader.ts`: the copy of a conversation a host's OpenCode exported.

use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_shared_domain::js::stringify;
use kangentic_shared_types::{Number, TranscriptToolCounts, TranscriptUsage};
use serde_json::{Value, json};

use super::distro::parse_open_code_export;
use super::messages::OpenCodeRemoteMessageEntry;
use super::usage::{
    ToolCall, assistant_usage, tool_counts_of, tool_result_text, tool_result_tokens_of, usage_sum,
};
use crate::js;
use crate::store::TimeWindow;

/// `readOpenCodeExportFile(filePath)`: empty for a file that cannot be read. It blocks.
#[must_use]
pub fn read_open_code_export_file(files: &dyn Files, path: &str) -> Vec<OpenCodeRemoteMessageEntry> {
    files
        .read_text(path)
        .map_or_else(|_| Vec::new(), |text| parse_open_code_export(&text))
}

/// The messages from a position on. A position is the length of all messages before one, as JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeExportPart<'messages> {
    pub messages: &'messages [OpenCodeRemoteMessageEntry],
    pub first_position: u64,
    pub total_position: u64,
}

/// `openCodeExportFrom(messages, startPosition)`
#[must_use]
pub fn open_code_export_from(
    messages: &[OpenCodeRemoteMessageEntry],
    start_position: u64,
) -> OpenCodeExportPart<'_> {
    let mut position = 0;
    let mut first = None;
    for (index, OpenCodeRemoteMessageEntry { info, parts }) in messages.iter().enumerate() {
        if first.is_none() && position >= start_position {
            first = Some((index, position));
        }
        let message = json!({ "info": info, "parts": parts });
        position += js::length(&stringify(&message)) as u64;
    }
    let (index, first_position) = first.unwrap_or((messages.len(), start_position));
    OpenCodeExportPart {
        messages: &messages[index..],
        first_position,
        total_position: position,
    }
}

/// `openCodeExportUsage(messages)`
#[must_use]
pub fn open_code_export_usage(messages: &[OpenCodeRemoteMessageEntry]) -> Option<TranscriptUsage> {
    let answers = messages
        .iter()
        .filter(|message| message.info.get("role").and_then(Value::as_str) == Some("assistant"));
    usage_sum(answers.filter_map(|message| assistant_usage(message.info.get("tokens"))))
}

/// The tool calls of the messages in the window. A message without a time is in none but the whole one.
fn tool_calls_in(messages: &[OpenCodeRemoteMessageEntry], window: TimeWindow) -> Vec<ToolCall> {
    let in_window = messages.iter().filter(|message| {
        let created = js::number(js::record(&message.info, "time").get("created"));
        created.map_or(window == TimeWindow::default(), |created| window.holds(created))
    });
    let calls = in_window.flat_map(|message| &message.parts).filter_map(|part| {
        let text = |name| part.get(name).and_then(Value::as_str);
        if text("type") != Some("tool") {
            return None;
        }
        Some(ToolCall {
            id: text("callID")?.to_owned(),
            name: text("tool")?.to_owned(),
            characters: js::length(&tool_result_text(part.get("state"))) as u64,
        })
    });
    calls.collect()
}

/// `openCodeExportToolCounts(messages, timeWindow)`
#[must_use]
pub fn open_code_export_tool_counts(
    messages: &[OpenCodeRemoteMessageEntry],
    window: TimeWindow,
) -> Option<TranscriptToolCounts> {
    tool_counts_of(&tool_calls_in(messages, window))
}

/// `openCodeExportToolResultTokens(messages, timeWindow)`
#[must_use]
pub fn open_code_export_tool_result_tokens(
    messages: &[OpenCodeRemoteMessageEntry],
    window: TimeWindow,
) -> IndexMap<String, Number> {
    tool_result_tokens_of(&tool_calls_in(messages, window))
}
