//! `transcript-parser.ts`: a conversation, from the file Droid keeps it in.
//!
//! Only the lines of the type `message` are read. The file names no model, so no answer here has one.

use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::conversation::*;
use kangentic_shared_domain::js;
use kangentic_shared_domain::json_view::{self, JsonView, RecordView};
use kangentic_shared_types::{Number, TranscriptBlock, TranscriptEntry};
use serde_json::Value;

use super::session_id_capture::droid_sessions_dir_for_cwd;
use crate::Machine;
use crate::json;

/// A message without an id is named by its line, so everything that reads a part of a file counts lines.
const UUIDS_NUMBER_LINES: bool = true;

/// Where Droid keeps a conversation. It may not be there.
#[must_use]
pub fn droid_transcript_file_path(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> String {
    let folder = droid_sessions_dir_for_cwd(machine, cwd, place);
    machine.join(&[&folder, &format!("{agent_session_id}.jsonl")])
}

/// The conversation in a file, or its end when it is long. A file that is gone has no entries. It blocks.
#[must_use]
pub fn parse_droid_transcript(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
) -> Vec<TranscriptEntry> {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: MAX_PARSE_SOURCE_BYTES,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    if window.total_bytes == 0 {
        return Vec::new();
    }
    let first_line = i64::try_from(window.omitted_line_count).ok();
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    let entries = parse_lines(machine, agent_session_id, &lines);
    let history = jsonl_earlier_history(agent_session_id, &window, UUIDS_NUMBER_LINES);
    prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        Some(&history),
    )
}

/// One page of a conversation, older or newer than a place in it. It blocks.
pub fn read_droid_transcript_page(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let history = JsonlHistory {
        disk: &*machine.disk,
        path,
        now_ms: &|| machine.clock.now_ms(),
        count_lines: UUIDS_NUMBER_LINES,
    };
    read_jsonl_history_page(&history, request, &mut |lines| {
        parse_lines(machine, agent_session_id, lines)
    })
}

fn parse_lines(
    machine: &Machine,
    agent_session_id: &str,
    lines: &[JsonlLine<'_>],
) -> Vec<TranscriptEntry> {
    let mut entries = Vec::new();
    for line in lines {
        let first_new = entries.len();
        json_view::read_record(line.text, |record| {
            let uuid = record.filled_text("id").map_or_else(
                || format!("{agent_session_id}:{}", line.line.unwrap_or(0)),
                str::to_owned,
            );
            read_record(machine, record, uuid, &mut entries);
        });
        stamp_origin(&mut entries[first_new..], agent_session_id, line.byte);
    }
    entries
}

fn read_record(
    machine: &Machine,
    record: &RecordView<'_>,
    uuid: String,
    entries: &mut Vec<TranscriptEntry>,
) {
    if record.text("type") != Some("message") {
        return;
    }
    let Some(message) = record.object("message") else {
        return;
    };
    let Some(content) = message.list("content") else {
        return;
    };
    let ts = record
        .text("timestamp")
        .and_then(|time| js::parse_date(time, &machine.zone))
        .unwrap_or_else(|| machine.clock.now_ms())
        .into();
    let blocks = content.iter().filter_map(JsonView::as_object);
    match message.text("role") {
        Some("user") => read_user(blocks, &uuid, ts, entries),
        Some("assistant") => {
            let blocks: Vec<TranscriptBlock> = blocks.filter_map(block_of).collect();
            if !blocks.is_empty() {
                entries.push(TranscriptEntry::Assistant {
                    uuid,
                    ts,
                    ts_precision: None,
                    model: None,
                    agent_name: None,
                    usage: None,
                    blocks,
                    origin: None,
                });
            }
        }
        _ => {}
    }
}

/// `block.type === 'text' && typeof block.text === 'string'`
fn text_of<'block>(block: &'block RecordView<'_>) -> Option<&'block str> {
    let is_text = block.text("type") == Some("text");
    block.text("text").filter(|_| is_text)
}

/// The results of the tools come first, then what the user wrote.
fn read_user<'a>(
    blocks: impl Iterator<Item = &'a RecordView<'a>>,
    uuid: &str,
    ts: Number,
    entries: &mut Vec<TranscriptEntry>,
) {
    let mut texts = Vec::new();
    for block in blocks {
        if block.text("type") == Some("tool_result") {
            entries.push(TranscriptEntry::ToolResult {
                uuid: uuid.to_owned(),
                ts,
                ts_precision: None,
                tool_use_id: block.text("tool_use_id").unwrap_or("").to_owned(),
                content: result_text(block.get("content")),
                is_error: Some(block.is_true("is_error")),
                approval: None,
                plan: None,
                answers: None,
                origin: None,
            });
        }
        texts.extend(text_of(block));
    }
    if !texts.is_empty() {
        entries.push(TranscriptEntry::User {
            uuid: uuid.to_owned(),
            ts,
            ts_precision: None,
            text: texts.join("\n"),
            origin: None,
            interrupt: None,
        });
    }
}

fn block_of(block: &RecordView<'_>) -> Option<TranscriptBlock> {
    match block.text("type")? {
        "text" => {
            let text = block.text("text")?.to_owned();
            Some(TranscriptBlock::Text { text })
        }
        "thinking" => {
            let text = block.filled_text("thinking")?.to_owned();
            Some(TranscriptBlock::Thinking { text })
        }
        "tool_use" => Some(TranscriptBlock::ToolUse {
            id: block.text("id").unwrap_or("").to_owned(),
            name: block.text("name").unwrap_or("tool").to_owned(),
            // Droid writes an input on every call. One without it would have no such key in the original.
            input: block
                .get("input")
                .map_or(Value::Null, json::as_javascript_holds_it),
            asks_user: None,
        }),
        _ => None,
    }
}

/// A result is a text, or a list of blocks.
fn result_text(content: Option<&JsonView<'_>>) -> String {
    let text_of_part = |part: &JsonView<'_>| match part {
        JsonView::Text(text) => Some(text.clone().into_owned()),
        JsonView::Object(block) if block.text("type") == Some("image") => {
            Some("[image]".to_owned())
        }
        JsonView::Object(block) => text_of(block).map(str::to_owned),
        _ => None,
    };
    match content {
        Some(JsonView::Text(text)) => text.clone().into_owned(),
        Some(JsonView::List(parts)) => {
            let texts: Vec<String> = parts.iter().filter_map(text_of_part).collect();
            texts.join("\n")
        }
        _ => String::new(),
    }
}
