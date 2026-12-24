//! `tool-results-written.ts`: whether the conversation already holds every result of the message a call belongs to.
//! Claude starts several calls in one message, and writes each result some time after the hook for it ran.

use std::collections::{HashMap, HashSet};

use kangentic_agent_common::agent::cli_print::parse_json_line;
use kangentic_agent_launch::conversation::{JsonlWindowOptions, read_jsonl_window};
use kangentic_agent_launch::disk::Disk;
use serde_json::Value;

pub const TOOL_RESULTS_WINDOW_BYTES: u64 = 1024 * 1024;
pub const TOOL_RESULTS_FIRST_WINDOW_BYTES: u64 = 64 * 1024;

/// `toolResultsWrittenIn(lines, toolUseId)`. `None` when these lines do not hold the call.
#[must_use]
pub fn tool_results_written_in<'line>(
    lines: impl IntoIterator<Item = &'line str>,
    tool_use_id: &str,
) -> Option<bool> {
    let mut calls: HashMap<String, Vec<String>> = HashMap::new();
    let mut results = HashSet::new();
    let mut message_of_call = None;
    let of_a_tool = |line: &&str| line.contains("\"tool_use\"") || line.contains("\"tool_result\"");
    for entry in lines.into_iter().filter(of_a_tool).filter_map(parse_json_line) {
        let entry_type = entry.get("type").and_then(Value::as_str);
        let Some(message) = entry.get("message").and_then(Value::as_object) else {
            continue;
        };
        let message_id = message.get("id").and_then(Value::as_str);
        let message_id = message_id.filter(|id| !id.is_empty());
        for block in message
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |key: &str| block.get(key).and_then(Value::as_str);
            match (entry_type, text("type")) {
                (Some("assistant"), Some("tool_use")) => {
                    let Some((id, message_id)) = text("id").zip(message_id) else {
                        continue;
                    };
                    let calls = calls.entry(message_id.to_owned()).or_default();
                    calls.push(id.to_owned());
                    if id == tool_use_id {
                        message_of_call = Some(message_id.to_owned());
                    }
                }
                (Some("user"), Some("tool_result")) => {
                    results.extend(text("tool_use_id").map(str::to_owned));
                }
                _ => {}
            }
        }
    }
    let calls = calls.get(&message_of_call?)?;
    Some(calls.iter().all(|id| results.contains(id)))
}

/// `readToolResultsWritten(filePath, toolUseId)`: the same for the end of a file. A short part of it answers most
/// questions.
#[must_use]
pub fn read_tool_results_written(disk: &dyn Disk, path: &str, tool_use_id: &str) -> Option<bool> {
    let read = |max_bytes| {
        let options = JsonlWindowOptions {
            start_byte: None,
            max_bytes,
            count_omitted_lines: false,
        };
        let window = read_jsonl_window(disk, path, options);
        let answer = tracing::trace_span!("transcript:parse-tool-results")
            .in_scope(|| tool_results_written_in(window.text.split('\n'), tool_use_id));
        (answer, window.total_bytes)
    };
    let (answer, total_bytes) = read(TOOL_RESULTS_FIRST_WINDOW_BYTES);
    if answer == Some(false) || total_bytes <= TOOL_RESULTS_FIRST_WINDOW_BYTES {
        return answer;
    }
    read(TOOL_RESULTS_WINDOW_BYTES).0
}
