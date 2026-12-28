//! `transcript-parser.ts`, and the reader of `session-history-parser.ts`: the conversation Qwen writes, one JSON
//! record a line.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    count_newlines_before, jsonl_earlier_history, prepend_truncation_marker,
    read_jsonl_history_page, read_jsonl_window, split_jsonl_lines, stamp_origin,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{
    Number, SessionHistoryParseResult, SessionUsage, SessionUsageContextWindow, SessionUsageCost,
    SessionUsageModel, TranscriptBlock, TranscriptEntry, TranscriptTurnUsage,
};
use serde_json::{Map, Value};

use crate::js;
use crate::spawn::ParsedTranscriptWindow;

/// A record without an id gets one from the number of its line.
const UUIDS_NUMBER_LINES: bool = true;

/// `qwenTurnUsage(usageMetadata)`: what one answer cost. The prompt's count holds the cached part.
///
/// Some models count their thoughts in the answer and some beside it. The total says which.
#[must_use]
pub fn turn_usage(metadata: Option<&Value>) -> Option<TranscriptTurnUsage> {
    let metadata = metadata?.as_object()?;
    let count = |name: &str| js::number(metadata.get(name)).map_or(0.0, |count| count.max(0.0));
    let (prompt, cached) = (count("promptTokenCount"), count("cachedContentTokenCount"));
    let (candidates, thoughts) = (count("candidatesTokenCount"), count("thoughtsTokenCount"));
    let total = count("totalTokenCount");
    if [prompt, cached, candidates, thoughts]
        .iter()
        .all(|&count| count == 0.0)
    {
        return None;
    }
    let derived = total - prompt;
    let is_derived = total > 0.0 && derived >= candidates && derived <= candidates + thoughts;
    Some(TranscriptTurnUsage {
        input_tokens: Number::new((prompt - cached).max(0.0)),
        output_tokens: Number::new(if is_derived { derived } else { candidates }),
        cache_creation_input_tokens: Number::ZERO,
        cache_read_input_tokens: Number::new(cached),
    })
}

/// `qwenFunctionResponseText(response)`: what a tool answered.
#[must_use]
pub fn function_response_text(response: Option<&Value>) -> String {
    match response {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(response) => match response.get("output") {
            Some(Value::String(output)) => output.clone(),
            _ => js::stringify_pretty(response),
        },
    }
}

/// The parts of a record's message. `None` when it is not in Qwen's shape.
pub(super) fn parts_of(record: &Map<String, Value>) -> Option<&Vec<Value>> {
    record.get("message")?.as_object()?.get("parts")?.as_array()
}

/// A text, or an empty one.
fn text_or_empty(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// What a conversation's lines are read with.
struct LineReader<'a> {
    agent_session_id: &'a str,
    now_ms: &'a dyn Fn() -> i64,
}

impl LineReader<'_> {
    /// `parseQwenLines(agentSessionId, lines)`
    fn read(&self, lines: &[JsonlLine<'_>]) -> Vec<TranscriptEntry> {
        // `timeSyncWork`
        let _span = tracing::trace_span!("transcript:parse-qwen").entered();
        let mut entries = Vec::new();
        for line in lines {
            let first_new = entries.len();
            self.read_record(line, &mut entries);
            stamp_origin(&mut entries[first_new..], self.agent_session_id, line.byte);
        }
        entries
    }

    /// `parseTimestamp(value)`: a record without a time gets the current one.
    fn timestamp(&self, value: Option<&Value>) -> Number {
        let written = value.and_then(Value::as_str).and_then(js::parse_date);
        #[expect(
            clippy::cast_precision_loss,
            reason = "JavaScript keeps a time in the same type"
        )]
        Number::new(written.unwrap_or_else(|| (self.now_ms)() as f64))
    }

    /// `parseQwenRecord(agentSessionId, line, lineNumber, entries)`
    fn read_record(&self, line: &JsonlLine<'_>, entries: &mut Vec<TranscriptEntry>) {
        let Some(record) = js::parse_object(line.text) else {
            return;
        };
        let kind = record.get("type").and_then(Value::as_str);
        let Some(parts) = parts_of(&record) else {
            return;
        };
        let uuid = js::full_text(record.get("uuid")).map_or_else(
            || format!("{}:{}", self.agent_session_id, line.line.unwrap_or(0)),
            str::to_owned,
        );
        let ts = self.timestamp(record.get("timestamp"));
        match kind {
            Some(kind @ ("user" | "tool_result")) => {
                let text = read_user_parts(parts, &uuid, ts, entries);
                let text = js::trim(&text);
                if kind == "user" && !text.is_empty() {
                    entries.push(TranscriptEntry::User {
                        uuid,
                        ts,
                        ts_precision: None,
                        text: text.to_owned(),
                        origin: None,
                        interrupt: None,
                    });
                }
            }
            Some("assistant") => {
                let blocks: Vec<TranscriptBlock> = parts.iter().filter_map(answer_block).collect();
                if !blocks.is_empty() {
                    entries.push(TranscriptEntry::Assistant {
                        uuid,
                        ts,
                        ts_precision: None,
                        model: record
                            .get("model")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        agent_name: None,
                        usage: turn_usage(record.get("usageMetadata")),
                        blocks,
                        origin: None,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Adds the answers of tools among the parts, and gives the text of the others.
fn read_user_parts(
    parts: &[Value],
    uuid: &str,
    ts: Number,
    entries: &mut Vec<TranscriptEntry>,
) -> String {
    let mut text = String::new();
    for part in parts.iter().filter_map(Value::as_object) {
        if let Some(Value::Object(response)) = part.get("functionResponse") {
            entries.push(TranscriptEntry::ToolResult {
                uuid: uuid.to_owned(),
                ts,
                ts_precision: None,
                tool_use_id: text_or_empty(response.get("id")),
                content: function_response_text(response.get("response")),
                is_error: None,
                approval: None,
                plan: None,
                answers: None,
                origin: None,
            });
        } else if let Some(Value::String(part)) = part.get("text") {
            text.push_str(part);
        }
    }
    text
}

fn answer_block(part: &Value) -> Option<TranscriptBlock> {
    let part = part.as_object()?;
    if let Some(Value::Object(call)) = part.get("functionCall") {
        let name = call.get("name").and_then(Value::as_str).unwrap_or("tool");
        return Some(TranscriptBlock::ToolUse {
            id: text_or_empty(call.get("id")),
            name: name.to_owned(),
            // The original leaves the member out for a call without arguments. The shared type always has it.
            input: call.get("args").cloned().map_or(Value::Null, js::in_order),
            asks_user: None,
        });
    }
    let text = part.get("text")?.as_str()?;
    if js::trim(text).is_empty() {
        return None;
    }
    let text = text.to_owned();
    if part.get("thought") == Some(&Value::Bool(true)) {
        Some(TranscriptBlock::Thinking { text })
    } else {
        Some(TranscriptBlock::Text { text })
    }
}

/// A number of lines as the first line's number.
fn line_number(lines: u64) -> Option<i64> {
    i64::try_from(lines).ok()
}

/// `parseQwenTranscript(agentSessionId, filePath)`: the entries in the file's last `max_bytes`.
#[must_use]
pub fn parse_transcript(
    disk: &dyn Disk,
    now_ms: &dyn Fn() -> i64,
    agent_session_id: &str,
    path: &str,
    max_bytes: u64,
) -> Vec<TranscriptEntry> {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(disk, path, options);
    if window.total_bytes == 0 {
        return Vec::new();
    }
    let reader = LineReader {
        agent_session_id,
        now_ms,
    };
    let first_line = line_number(window.omitted_line_count);
    let entries = reader.read(&split_jsonl_lines(
        &window.text,
        window.start_byte,
        first_line,
    ));
    let history = jsonl_earlier_history(agent_session_id, &window, UUIDS_NUMBER_LINES);
    prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        Some(&history),
    )
}

/// `parseQwenTranscriptWindow(agentSessionId, filePath, startByte, maxBytes)`: the next part of a conversation.
///
/// The lines before it are only counted when a record here may need its number for an id.
#[must_use]
pub fn parse_transcript_window(
    disk: &dyn Disk,
    now_ms: &dyn Fn() -> i64,
    agent_session_id: &str,
    path: &str,
    start_byte: u64,
    max_bytes: u64,
) -> ParsedTranscriptWindow {
    static STARTS_WITH_ID: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"^\{\s*"uuid"\s*:\s*"[^"]"#, ""));
    let options = JsonlWindowOptions {
        start_byte: Some(start_byte),
        max_bytes,
        count_omitted_lines: false,
    };
    let window = read_jsonl_window(disk, path, options);
    let mut lines = split_jsonl_lines(&window.text, window.start_byte, Some(0));
    let has_no_id =
        |line: &JsonlLine<'_>| !line.text.is_empty() && !STARTS_WITH_ID.is_match(line.text);
    if lines.iter().any(has_no_id) {
        let first_line = line_number(count_newlines_before(disk, path, window.start_byte));
        lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    }
    let reader = LineReader {
        agent_session_id,
        now_ms,
    };
    ParsedTranscriptWindow {
        entries: reader.read(&lines),
        next_byte_offset: window.next_byte_offset,
        total_bytes: window.total_bytes,
        first_byte_offset: window.start_byte,
        end_byte: window.end_byte,
        source_path: Some(path.to_owned()),
    }
}

/// `readQwenTranscriptPage(agentSessionId, filePath, request)`
#[must_use]
pub fn read_transcript_page(
    disk: &dyn Disk,
    now_ms: &dyn Fn() -> i64,
    agent_session_id: &str,
    path: &str,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let history = JsonlHistory {
        disk,
        path,
        now_ms,
        count_lines: UUIDS_NUMBER_LINES,
    };
    let reader = LineReader {
        agent_session_id,
        now_ms,
    };
    read_jsonl_history_page(&history, request, &mut |lines| reader.read(lines))
}

/// `QwenSessionHistoryParser.parse(content, mode)`: how full the conversation is, by its last answer.
#[must_use]
pub fn parse_session_history(content: &str) -> SessionHistoryParseResult {
    let mut records = content.rsplit('\n').filter_map(js::parse_object);
    let is_answer = |record: &Map<String, Value>| {
        record.get("type").and_then(Value::as_str) == Some("assistant")
    };
    let usage = records.find(is_answer).map(|answer| {
        let count = |name: &str| {
            js::number(
                answer
                    .get("usageMetadata")
                    .and_then(|usage| usage.get(name)),
            )
        };
        let input = count("promptTokenCount").unwrap_or(0.0);
        let window = js::number(answer.get("contextWindowSize")).unwrap_or(0.0);
        let used = if window > 0.0 {
            (input / window) * 100.0
        } else {
            0.0
        };
        let model = text_or_empty(answer.get("model"));
        SessionUsage {
            context_window: SessionUsageContextWindow {
                used_percentage: Number::new(used),
                used_tokens: Number::new(input),
                cache_tokens: Number::new(count("cachedContentTokenCount").unwrap_or(0.0)),
                total_input_tokens: Number::new(input),
                total_output_tokens: Number::new(count("candidatesTokenCount").unwrap_or(0.0)),
                context_window_size: Number::new(window),
            },
            cost: SessionUsageCost {
                total_cost_usd: Number::ZERO,
                total_duration_ms: Number::ZERO,
            },
            model: SessionUsageModel {
                id: model.clone(),
                display_name: model,
                effort: None,
                reported_by_agent: None,
            },
            session_id: None,
            transcript_path: None,
            rate_limits: None,
            tool_call_count: None,
            first_capture_session_id: None,
        }
    });
    SessionHistoryParseResult {
        usage,
        events: Vec::new(),
        activity: None,
    }
}
