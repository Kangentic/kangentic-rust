//! `events.jsonl` as the conversation the app shows.

use std::collections::HashSet;
use std::ops::ControlFlow;

use indexmap::IndexMap;
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    jsonl_earlier_history, prepend_truncation_marker, read_jsonl_history_page, read_jsonl_window,
    split_jsonl_lines, stamp_origin, stream_jsonl_records,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype, TranscriptToolCounts,
    TranscriptUsage,
};
use serde_json::Value;

use crate::Machine;
use crate::json::{
    Record, as_javascript_holds_it, filled_text, number, object, parse_record, text,
};
use crate::text::filled;
use crate::tool_counts::tool_counts;

/// Every record has an id, so no entry needs the number of its line.
const PAGES_COUNT_LINES: bool = false;

/// `parseCopilotTranscript(agentSessionId, filePath)`: the end of the conversation, `parse_window_bytes` of it.
#[must_use]
pub fn parse_copilot_transcript(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    parse_window_bytes: u64,
) -> Vec<TranscriptEntry> {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: parse_window_bytes,
        count_omitted_lines: PAGES_COUNT_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    if window.total_bytes == 0 {
        return Vec::new();
    }
    let lines = split_jsonl_lines(&window.text, window.start_byte, None);
    let entries = parse_copilot_lines(machine, agent_session_id, &lines);
    let history = jsonl_earlier_history(agent_session_id, &window, PAGES_COUNT_LINES);
    prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        Some(&history),
    )
}

/// `readCopilotTranscriptPage(agentSessionId, filePath, request)`
#[must_use]
pub fn read_copilot_transcript_page(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let history = JsonlHistory {
        disk: &*machine.disk,
        path,
        now_ms: &|| machine.clock.now_ms(),
        count_lines: PAGES_COUNT_LINES,
    };
    let mut parse_lines =
        |lines: &[JsonlLine<'_>]| parse_copilot_lines(machine, agent_session_id, lines);
    read_jsonl_history_page(&history, request, &mut parse_lines)
}

fn parse_copilot_lines(
    machine: &Machine,
    agent_session_id: &str,
    lines: &[JsonlLine<'_>],
) -> Vec<TranscriptEntry> {
    tracing::trace_span!("transcript:parse-copilot").in_scope(|| {
        let mut entries = Vec::new();
        for line in lines {
            if let Some(mut entry) = parse_copilot_record(machine, agent_session_id, line) {
                stamp_origin(
                    std::slice::from_mut(&mut entry),
                    agent_session_id,
                    line.byte,
                );
                entries.push(entry);
            }
        }
        entries
    })
}

fn parse_copilot_record(
    machine: &Machine,
    agent_session_id: &str,
    line: &JsonlLine<'_>,
) -> Option<TranscriptEntry> {
    let record = parse_record(line.text)?;
    let data = object(&record, "data")?;
    let id = filled_text(&record, "id").map(str::to_owned);
    let uuid = id.unwrap_or_else(|| format!("{agent_session_id}@{}", line.byte));
    let ts = parse_timestamp(text(&record, "timestamp"), machine);
    let system = |uuid, subtype: TranscriptSystemSubtype, text: &str| TranscriptEntry::System {
        uuid,
        ts,
        ts_precision: None,
        subtype: subtype.into(),
        text: text.to_owned(),
        origin: None,
        earlier_history: None,
    };
    let said = |key| text(data, key).map(js::trim).unwrap_or_default();
    match text(&record, "type")? {
        "user.message" => {
            let text = filled(Some(said("content")))?.to_owned();
            Some(TranscriptEntry::User {
                uuid,
                ts,
                ts_precision: None,
                text,
                origin: None,
                interrupt: None,
            })
        }
        "assistant.message" => {
            let blocks = blocks_of_message(data);
            (!blocks.is_empty()).then_some(TranscriptEntry::Assistant {
                uuid,
                ts,
                ts_precision: None,
                model: None,
                agent_name: None,
                usage: None,
                blocks,
                origin: None,
            })
        }
        "tool.execution_complete" => {
            let has_failed = data.get("success") == Some(&Value::Bool(false));
            let result = object(data, "result").and_then(|result| text(result, "content"));
            let error = object(data, "error").and_then(|error| text(error, "message"));
            let content = if has_failed {
                error.or(result)
            } else {
                result.or(error)
            };
            Some(TranscriptEntry::ToolResult {
                uuid,
                ts,
                ts_precision: None,
                tool_use_id: text(data, "toolCallId").unwrap_or_default().to_owned(),
                content: content.unwrap_or_default().to_owned(),
                is_error: has_failed.then_some(true),
                approval: None,
                plan: None,
                answers: None,
                origin: None,
            })
        }
        "session.compaction_complete" => {
            if data.get("success") == Some(&Value::Bool(false)) {
                return None;
            }
            let summary = filled(Some(said("summaryContent"))).unwrap_or("Conversation compacted");
            Some(system(uuid, TranscriptSystemSubtype::Compaction, summary))
        }
        "session.resume" => Some(system(
            uuid,
            TranscriptSystemSubtype::SessionBoundary,
            "Session resumed",
        )),
        _ => None,
    }
}

fn blocks_of_message(data: &Record) -> Vec<TranscriptBlock> {
    let shown = |key| {
        let text = text(data, key).filter(|text| !js::trim(text).is_empty());
        text.map(str::to_owned)
    };
    let thinking = shown("reasoningText").map(|text| TranscriptBlock::Thinking { text });
    let said = shown("content").map(|text| TranscriptBlock::Text { text });
    let requests = data.get("toolRequests").and_then(Value::as_array);
    let requests = requests.into_iter().flatten().filter_map(Value::as_object);
    let calls = requests.map(|request| TranscriptBlock::ToolUse {
        id: text(request, "toolCallId").unwrap_or_default().to_owned(),
        name: text(request, "name").unwrap_or("tool").to_owned(),
        // The original has no `input` at all for a call without arguments.
        input: request
            .get("arguments")
            .map_or(Value::Null, as_javascript_holds_it),
        asks_user: None,
    });
    thinking.into_iter().chain(said).chain(calls).collect()
}

/// A time Copilot wrote, or now when it wrote none that can be read.
fn parse_timestamp(written: Option<&str>, machine: &Machine) -> Number {
    let parsed = written.and_then(|text| js::parse_date(text, &machine.time_zone));
    Number::new(parsed.unwrap_or_else(|| machine.clock.now_ms()) as f64)
}

/// `copilotTranscriptUsage(filePath)`: what the last run of the CLI says that the session used. `None` when the file
/// cannot be read to its end, or tells no usage.
#[must_use]
pub fn copilot_transcript_usage(machine: &Machine, path: &str) -> Option<TranscriptUsage> {
    let mut latest = None;
    let read_whole_file = stream_jsonl_records(&*machine.disk, path, |record, _| {
        if text(&record, "type") == Some("session.shutdown") {
            let metrics = object(&record, "data").and_then(|data| object(data, "modelMetrics"));
            latest = metrics.and_then(usage_of_models).or_else(|| latest.take());
        }
        ControlFlow::Continue(())
    });
    latest.filter(|_| read_whole_file)
}

fn usage_of_models(metrics: &Record) -> Option<TranscriptUsage> {
    let usages = || {
        let metrics = metrics.values().filter_map(Value::as_object);
        metrics.filter_map(|metric| object(metric, "usage"))
    };
    let total = |key| {
        let counts = usages().filter_map(|usage| number(usage, key));
        counts.fold(None, |total: Option<f64>, count| {
            Some(total.unwrap_or(0.0) + count)
        })
    };
    let (input, output) = (total("inputTokens"), total("outputTokens"));
    (input.is_some() || output.is_some()).then(|| TranscriptUsage {
        input_tokens: Number::new(input.unwrap_or(0.0)),
        output_tokens: Number::new(output.unwrap_or(0.0)),
    })
}

/// `copilotTranscriptToolCounts(filePath)`, which counts the calls of the whole conversation.
#[must_use]
pub fn copilot_transcript_tool_counts(
    machine: &Machine,
    path: &str,
) -> Option<TranscriptToolCounts> {
    let mut seen_ids = HashSet::new();
    let mut counts: IndexMap<String, u32> = IndexMap::new();
    let read_whole_file = stream_jsonl_records(&*machine.disk, path, |record, _| {
        if text(&record, "type") == Some("tool.execution_start")
            && let Some(data) = object(&record, "data")
            && filled_text(data, "toolCallId").is_none_or(|id| seen_ids.insert(id.to_owned()))
        {
            let name = filled_text(data, "toolName").unwrap_or("tool");
            *counts.entry(name.to_owned()).or_default() += 1;
        }
        ControlFlow::Continue(())
    });
    if read_whole_file {
        tool_counts(counts)
    } else {
        None
    }
}
