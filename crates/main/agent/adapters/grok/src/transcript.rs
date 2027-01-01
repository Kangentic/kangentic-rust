//! `transcript-parser.ts`: a session's files as the conversation the app shows, its tokens and its tool calls.
//!
//! Newer versions of Grok write a conversation in Cursor's form. The older ones have a form of their own, without
//! times.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_cursor::{
    cursor_assistant_blocks, cursor_displayed_user_text, cursor_minute_mark,
    cursor_timestamp_before, cursor_user_timestamp_ms,
};
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindow, JsonlWindowOptions, TranscriptPageRead,
    TranscriptPageReadRequest, jsonl_earlier_history, prepend_truncation_marker,
    read_jsonl_history_page, read_jsonl_window, split_jsonl_lines, stamp_origin,
    stream_jsonl_records,
};
use kangentic_shared_types::{
    Number, PerToolStat, TranscriptBlock, TranscriptEntry, TranscriptTimestampPrecision,
    TranscriptToolCounts, TranscriptUsage,
};
use serde_json::Value;

use super::session_paths::{
    grok_agent_host_usage_path, grok_transcript_read_path, grok_updates_path,
};
use crate::json::{
    Record, as_javascript_holds_it, filled_text, list, object, parse, parse_record, text,
};
use crate::{Machine, ParsedTranscript, ParsedTranscriptWindow};

/// An entry is named by the number of its line, so lines are counted.
const UUIDS_NUMBER_LINES: bool = true;

/// `parseGrokTranscript(agentSessionId, cwd, place)`: the end of the conversation, `parse_window_bytes` of it.
#[must_use]
pub fn parse_grok_transcript(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    parse_window_bytes: u64,
) -> ParsedTranscript {
    let path = grok_transcript_read_path(machine, cwd, agent_session_id, place);
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: parse_window_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, &path, options);
    if window.total_bytes == 0 {
        return ParsedTranscript::default();
    }
    let entries = entries_of_window(machine, agent_session_id, &path, &window);
    let history = jsonl_earlier_history(agent_session_id, &window, UUIDS_NUMBER_LINES);
    let (omitted, total) = (window.omitted_bytes, window.total_bytes);
    ParsedTranscript {
        entries: prepend_truncation_marker(entries, omitted, total, Some(&history)),
        source_path: Some(path),
    }
}

/// `parseGrokTranscriptWindow(agentSessionId, filePath, startByte, maxBytes)`
#[must_use]
pub fn parse_grok_transcript_window(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    start_byte: u64,
    max_bytes: u64,
) -> ParsedTranscriptWindow {
    let options = JsonlWindowOptions {
        start_byte: Some(start_byte),
        max_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    ParsedTranscriptWindow {
        entries: entries_of_window(machine, agent_session_id, path, &window),
        source_path: Some(path.to_owned()),
        next_byte_offset: window.next_byte_offset,
        total_bytes: window.total_bytes,
        first_byte_offset: window.start_byte,
        end_byte: window.end_byte,
    }
}

fn entries_of_window(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    window: &JsonlWindow,
) -> Vec<TranscriptEntry> {
    let first_line = i64::try_from(window.omitted_line_count).ok();
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    parse_grok_lines(machine, agent_session_id, path, &lines, window.start_byte)
}

/// `readGrokTranscriptPage(agentSessionId, filePath, request)`
#[must_use]
pub fn read_grok_transcript_page(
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
    let mut parse_lines = |lines: &[JsonlLine<'_>]| {
        let start_byte = lines.first().map_or(0, |line| line.byte);
        parse_grok_lines(machine, agent_session_id, path, lines, start_byte)
    };
    read_jsonl_history_page(&history, request, &mut parse_lines)
}

/// The time the last message of the user told, in milliseconds. An answer has none of its own.
struct CarriedClock<'a> {
    machine: &'a Machine,
    path: &'a str,
    /// Where the lines start. The time before them is looked up in the file once it is needed.
    start_byte: u64,
    told_ms: Option<i64>,
}

impl CarriedClock<'_> {
    fn read(&mut self) -> i64 {
        let earlier = || cursor_timestamp_before(&*self.machine.disk, self.path, self.start_byte);
        *self.told_ms.get_or_insert_with(|| earlier().unwrap_or(0))
    }
}

/// `parseGrokLines(agentSessionId, lines, earlierTimestampMs)`
fn parse_grok_lines(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    lines: &[JsonlLine<'_>],
    start_byte: u64,
) -> Vec<TranscriptEntry> {
    tracing::trace_span!("transcript:parse-grok").in_scope(|| {
        let now = Number::new(machine.clock.now_ms() as f64);
        let mut clock = CarriedClock {
            machine,
            path,
            start_byte,
            told_ms: None,
        };
        let mut entries = Vec::new();
        for line in lines {
            let uuid = format!("{agent_session_id}:{}", line.line.unwrap_or(0));
            let entry =
                parse_record(line.text).and_then(|record| entry_of(uuid, &record, now, &mut clock));
            if let Some(entry) = entry {
                let first_new = entries.len();
                entries.push(entry);
                stamp_origin(&mut entries[first_new..], agent_session_id, line.byte);
            }
        }
        entries
    })
}

/// `parseGrokRecord(uuid, line, parseTimeTs, readCarriedClockMs, entries)`
fn entry_of(
    uuid: String,
    record: &Record,
    now: Number,
    clock: &mut CarriedClock<'_>,
) -> Option<TranscriptEntry> {
    if let Some(message) = object(record, "message") {
        match text(record, "role") {
            Some("user") => return agent_host_user_entry(uuid, message, clock),
            Some("assistant") => {
                let content = message.get("content").unwrap_or(&Value::Null);
                let blocks = cursor_assistant_blocks(content, &uuid);
                if blocks.is_empty() {
                    return None;
                }
                let ts = Number::new(clock.read() as f64);
                return Some(assistant_entry(
                    uuid,
                    ts,
                    cursor_minute_mark(ts),
                    None,
                    blocks,
                ));
            }
            _ => {}
        }
    }
    let model = || filled_text(record, "model_id").map(str::to_owned);
    match text(record, "type")? {
        "user" => {
            // Grok wrote a synthetic one itself.
            if filled_text(record, "synthetic_reason").is_some() {
                return None;
            }
            let said = extract_text_content(record.get("content"))?;
            Some(user_entry(
                uuid,
                now,
                None,
                unwrap_user_query(&said).to_owned(),
            ))
        }
        "reasoning" => {
            // `extractReasoningSummary(summary)`: read as any other content, but an object says nothing.
            let summary = record.get("summary").filter(|summary| !summary.is_object());
            let text = extract_text_content(summary)?;
            let blocks = vec![TranscriptBlock::Thinking { text }];
            Some(assistant_entry(uuid, now, None, model(), blocks))
        }
        "assistant" => {
            let said = extract_text_content(record.get("content"));
            let said = said.map(|text| TranscriptBlock::Text { text });
            let calls = list(record, "tool_calls").into_iter().flatten();
            let calls = calls.filter_map(Value::as_object).map(tool_use_block);
            let blocks: Vec<TranscriptBlock> = said.into_iter().chain(calls).collect();
            (!blocks.is_empty()).then(|| assistant_entry(uuid, now, None, model(), blocks))
        }
        "tool_result" => Some(TranscriptEntry::ToolResult {
            uuid,
            ts: now,
            ts_precision: None,
            tool_use_id: text(record, "tool_call_id").unwrap_or_default().to_owned(),
            content: extract_text_content(record.get("content")).unwrap_or_default(),
            is_error: None,
            approval: None,
            plan: None,
            answers: None,
            origin: None,
        }),
        _ => None,
    }
}

fn agent_host_user_entry(
    uuid: String,
    message: &Record,
    clock: &mut CarriedClock<'_>,
) -> Option<TranscriptEntry> {
    let stored = extract_text_content(message.get("content"))?;
    let shown = cursor_displayed_user_text(&stored).filter(|text| !text.is_empty())?;
    let own_ms = cursor_user_timestamp_ms(&stored).filter(|time| *time > 0);
    let ts = Number::new(own_ms.unwrap_or_else(|| clock.read()) as f64);
    clock.told_ms = own_ms.or(clock.told_ms);
    Some(user_entry(uuid, ts, cursor_minute_mark(ts), shown))
}

const fn user_entry(
    uuid: String,
    ts: Number,
    ts_precision: Option<TranscriptTimestampPrecision>,
    text: String,
) -> TranscriptEntry {
    TranscriptEntry::User {
        uuid,
        ts,
        ts_precision,
        text,
        origin: None,
        interrupt: None,
    }
}

const fn assistant_entry(
    uuid: String,
    ts: Number,
    ts_precision: Option<TranscriptTimestampPrecision>,
    model: Option<String>,
    blocks: Vec<TranscriptBlock>,
) -> TranscriptEntry {
    TranscriptEntry::Assistant {
        uuid,
        ts,
        ts_precision,
        model,
        agent_name: None,
        usage: None,
        blocks,
        origin: None,
    }
}

fn tool_use_block(call: &Record) -> TranscriptBlock {
    // `parseToolArguments(argumentsValue)`: a text that is not JSON is shown as it is.
    let input = match call.get("arguments") {
        None | Some(Value::Null) => Value::Object(Record::new()),
        Some(Value::String(arguments)) => {
            parse(arguments).unwrap_or_else(|| arguments.clone().into())
        }
        Some(arguments) => arguments.clone(),
    };
    TranscriptBlock::ToolUse {
        id: text(call, "id").unwrap_or_default().to_owned(),
        name: text(call, "name").unwrap_or("tool").to_owned(),
        input: as_javascript_holds_it(&input),
        asks_user: None,
    }
}

/// `extractTextContent(content)`: a text, the text of a block, or those of a list. `None` when there is none.
#[must_use]
pub fn extract_text_content(content: Option<&Value>) -> Option<String> {
    let said = match content? {
        Value::String(said) => said.clone(),
        Value::Object(block) => text(block, "text")?.to_owned(),
        Value::Array(blocks) => {
            let texts = blocks.iter().filter_map(|block| match block {
                Value::String(text) => Some(text.as_str()),
                block => text(block.as_object()?, "text"),
            });
            texts.collect::<Vec<_>>().join("\n")
        }
        _ => return None,
    };
    (!said.is_empty()).then_some(said)
}

/// `unwrapUserQuery(text)`
#[must_use]
pub fn unwrap_user_query(text: &str) -> &str {
    static QUERY: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^\s*<user_query>\r?\n?([\s\S]*?)\r?\n?<\/user_query>\s*$",
            "",
        )
    });
    QUERY.group(text, 1).unwrap_or(text)
}

/// `forEachUpdateRecord(...)`: `false` when the file could not be read to its end.
fn for_each_update(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    mut on_update: impl FnMut(&Record),
) -> bool {
    let path = grok_updates_path(machine, cwd, agent_session_id, place);
    stream_jsonl_records(&*machine.disk, &path, |record, _| {
        if let Some(update) = object(&record, "params").and_then(|params| object(params, "update"))
        {
            on_update(update);
        }
        ControlFlow::Continue(())
    })
}

/// `grokTranscriptUsage(agentSessionId, cwd, place)`: Grok adds a session's tokens up itself.
#[must_use]
pub fn grok_transcript_usage(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<TranscriptUsage> {
    let mut latest = None;
    let is_whole = for_each_update(machine, agent_session_id, cwd, place, |update| {
        if text(update, "sessionUpdate") == Some("turn_completed")
            && let Some(usage) = object(update, "usage")
            && let Some(usage) = usage_of(usage.get("inputTokens"), usage.get("outputTokens"))
        {
            latest = Some(usage);
        }
    });
    latest.filter(|_| is_whole).or_else(|| {
        // `grokAgentHostUsage(agentSessionId, place)`
        let path = grok_agent_host_usage_path(machine, agent_session_id, place);
        let usage = parse_record(&machine.disk.read_text(&path).ok()?)?;
        let given = |key: &str| usage.get(key).filter(|value| !value.is_null());
        usage_of(
            given("totalInputTokens").or_else(|| given("inputTokens")),
            given("totalOutputTokens").or_else(|| given("outputTokens")),
        )
    })
}

fn usage_of(input: Option<&Value>, output: Option<&Value>) -> Option<TranscriptUsage> {
    Some(TranscriptUsage {
        input_tokens: Number::new(input?.as_f64()?),
        output_tokens: Number::new(output?.as_f64()?),
    })
}

/// `grokTranscriptToolCounts(agentSessionId, cwd, place)`
#[must_use]
pub fn grok_transcript_tool_counts(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<TranscriptToolCounts> {
    let mut seen = HashSet::new();
    let mut counts: IndexMap<String, u32> = IndexMap::new();
    let is_whole = for_each_update(machine, agent_session_id, cwd, place, |update| {
        if text(update, "sessionUpdate") == Some("tool_call")
            && filled_text(update, "toolCallId").is_none_or(|id| seen.insert(id.to_owned()))
        {
            *counts.entry(tool_call_name(update).to_owned()).or_default() += 1;
        }
    });
    if !is_whole || counts.is_empty() {
        return None;
    }
    let total: u32 = counts.values().sum();
    counts.sort_by(|_, left, _, right| right.cmp(left));
    let stat = |(tool_name, count)| PerToolStat {
        tool_name,
        call_count: Number::new(f64::from(count)),
        total_duration_ms: Number::ZERO,
        interrupted_count: Number::ZERO,
        waited_count: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
        result_tokens: None,
    };
    Some(TranscriptToolCounts {
        tool_call_count: Number::new(f64::from(total)),
        tool_breakdown: counts.into_iter().map(stat).collect(),
    })
}

/// `grokToolCallName(update)`
fn tool_call_name(update: &Record) -> &str {
    let tool = object(update, "_meta").and_then(|meta| object(meta, "x.ai/tool"));
    tool.and_then(|tool| filled_text(tool, "name"))
        .or_else(|| filled_text(update, "title"))
        .unwrap_or("tool")
}
