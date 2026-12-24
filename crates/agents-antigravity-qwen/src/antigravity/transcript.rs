//! `transcript-parser.ts`: the conversation agy writes, one JSON step a line.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    TranscriptTailCache, UserTurnRecord, jsonl_earlier_history, prepend_truncation_marker,
    read_jsonl_history_page, read_jsonl_window, scan_for_submitted_text, split_jsonl_lines, stamp_origin,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{
    Number, PerToolStat, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype, TranscriptToolCounts,
};
use serde_json::{Map, Value};

use crate::js;
use crate::spawn::ParsedTranscript;

/// agy numbers its steps, so an entry's id never needs the number of its line.
const UUIDS_NUMBER_LINES: bool = false;

/// agy cuts the time of a step to the whole second, so a message seems older than the moment it was sent.
const TRANSCRIPT_TIMESTAMP_SLACK_MS: f64 = 5_000.0;

struct Step {
    index: f64,
    members: Map<String, Value>,
    position: u64,
}

impl Step {
    fn text(&self, name: &str) -> Option<&str> {
        self.members.get(name)?.as_str()
    }

    /// The trimmed text, unless nothing is left of it.
    fn trimmed(&self, name: &str) -> Option<String> {
        self.text(name)
            .map(js::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }
}

/// The steps in their own order. Of a step that was written twice, the later line counts.
fn order_steps(lines: &[JsonlLine<'_>]) -> Vec<Step> {
    let mut by_index: IndexMap<u64, Step> = IndexMap::new();
    for line in lines {
        let Some(members) = js::trim(line.text)
            .starts_with('{')
            .then(|| js::parse_object(js::trim(line.text)))
            .flatten()
        else {
            continue;
        };
        let Some(index) = js::number(members.get("step_index")) else {
            continue;
        };
        let step = Step {
            index,
            members,
            position: line.byte,
        };
        // A map of JavaScript takes 0 and -0 for one key.
        by_index.insert((index + 0.0).to_bits(), step);
    }
    let mut steps: Vec<Step> = by_index.into_values().collect();
    steps.sort_by(|left, right| left.index.total_cmp(&right.index));
    steps
}

/// `extractUserRequestText(content)`: what the user typed, without what agy adds around it.
#[must_use]
pub fn extract_user_request_text(content: &str) -> String {
    static REQUEST: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<USER_REQUEST>\n?([\s\S]*?)\n?</USER_REQUEST>", ""));
    js::trim(REQUEST.group(content, 1).unwrap_or(content)).to_owned()
}

fn numbered(items: impl Iterator<Item = Value>) -> Vec<(String, Value)> {
    let keyed = items.enumerate();
    keyed.map(|(index, item)| (index.to_string(), item)).collect()
}

/// `decodeToolArgs(args)`: agy writes each argument as JSON in a text.
fn decode_tool_args(args: Option<&Value>) -> Value {
    // What Object.entries reads: a list and a text have their positions as keys.
    let members: Vec<(String, Value)> = match args {
        Some(Value::Object(members)) => members.clone().into_iter().collect(),
        Some(Value::Array(items)) => numbered(items.iter().cloned()),
        Some(Value::String(text)) => numbered(
            text.encode_utf16()
                .map(|unit| String::from_utf16_lossy(&[unit]).into()),
        ),
        _ => Vec::new(),
    };
    let decode = |value: &Value| {
        value
            .as_str()
            .and_then(js::parse_json)
            .unwrap_or_else(|| value.clone())
    };
    let decoded = members.into_iter().map(|(key, value)| (key, decode(&value)));
    js::in_order(Value::Object(decoded.collect()))
}

/// `parseAntigravityLines(lines, agentSessionId)`
fn parse_lines(lines: &[JsonlLine<'_>], agent_session_id: Option<&str>) -> Vec<TranscriptEntry> {
    let mut entries = Vec::new();
    let mut last_tool_use_id: Option<String> = None;
    for step in order_steps(lines) {
        let index = Number::new(step.index);
        let uuid = agent_session_id.map_or_else(
            || format!("step-{index}"),
            |session_id| format!("{session_id}:step-{index}"),
        );
        let ts = Number::new(
            js::full_text(step.members.get("created_at"))
                .and_then(js::parse_date)
                .unwrap_or(0.0),
        );
        let entry = match step.text("type") {
            Some("USER_INPUT") => step.text("content").map(|content| TranscriptEntry::User {
                uuid,
                ts,
                ts_precision: None,
                text: extract_user_request_text(content),
                origin: None,
                interrupt: None,
            }),
            Some("PLANNER_RESPONSE") => {
                last_tool_use_id = None;
                let blocks = response_blocks(&step, &uuid, &mut last_tool_use_id);
                (!blocks.is_empty()).then(|| TranscriptEntry::Assistant {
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
            Some("ERROR_MESSAGE") => {
                step.text("content")
                    .zip(last_tool_use_id.clone())
                    .map(|(content, tool_use_id)| TranscriptEntry::ToolResult {
                        uuid,
                        ts,
                        ts_precision: None,
                        tool_use_id,
                        content: js::trim(content).to_owned(),
                        is_error: Some(true),
                        approval: None,
                        plan: None,
                        answers: None,
                        origin: None,
                    })
            }
            Some("CHECKPOINT") => step.text("content").map(|content| TranscriptEntry::System {
                uuid,
                ts,
                ts_precision: None,
                subtype: TranscriptSystemSubtype::Compaction.into(),
                text: js::trim(content).to_owned(),
                origin: None,
                earlier_history: None,
            }),
            _ => None,
        };
        let first_new = entries.len();
        entries.extend(entry);
        if let Some(session_id) = agent_session_id {
            stamp_origin(&mut entries[first_new..], session_id, step.position);
        }
    }
    entries
}

fn response_blocks(step: &Step, uuid: &str, last_tool_use_id: &mut Option<String>) -> Vec<TranscriptBlock> {
    let mut blocks = Vec::new();
    blocks.extend(
        step.trimmed("thinking")
            .map(|text| TranscriptBlock::Thinking { text }),
    );
    blocks.extend(step.trimmed("content").map(|text| TranscriptBlock::Text { text }));
    let calls = step.members.get("tool_calls").and_then(Value::as_array);
    for (call_index, call) in calls.into_iter().flatten().enumerate() {
        let Some(name) = call.get("name").and_then(Value::as_str) else {
            continue;
        };
        let id = format!("{uuid}-tool-{call_index}");
        blocks.push(TranscriptBlock::ToolUse {
            id: id.clone(),
            name: name.to_owned(),
            input: decode_tool_args(call.get("args")),
            asks_user: None,
        });
        *last_tool_use_id = Some(id);
    }
    blocks
}

/// `parseAntigravityTranscriptFile(sourcePath, agentSessionId)`: the entries in the file's last `max_bytes`.
#[must_use]
pub fn parse_transcript_file(
    disk: &dyn Disk,
    path: &str,
    agent_session_id: Option<&str>,
    max_bytes: u64,
) -> ParsedTranscript {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(disk, path, options);
    let mut parsed = ParsedTranscript {
        source_path: Some(path.to_owned()),
        ..ParsedTranscript::default()
    };
    if window.total_bytes == 0 {
        return parsed;
    }
    let agent_session_id = agent_session_id.filter(|id| !id.is_empty());
    let entries = parse_lines(
        &split_jsonl_lines(&window.text, window.start_byte, None),
        agent_session_id,
    );
    let history = agent_session_id.map(|id| jsonl_earlier_history(id, &window, UUIDS_NUMBER_LINES));
    parsed.entries = prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        history.as_ref(),
    );
    parsed
}

/// `readAntigravityTranscriptPage(agentSessionId, filePath, request)`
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
    let agent_session_id = Some(agent_session_id).filter(|id| !id.is_empty());
    read_jsonl_history_page(&history, request, &mut |lines| {
        parse_lines(lines, agent_session_id)
    })
}

/// The calls of each tool in a conversation. `None` when it has none.
#[must_use]
pub fn tool_counts(entries: &[TranscriptEntry]) -> Option<TranscriptToolCounts> {
    let mut by_tool: IndexMap<&str, usize> = IndexMap::new();
    for entry in entries {
        let TranscriptEntry::Assistant { blocks, .. } = entry else {
            continue;
        };
        for block in blocks {
            if let TranscriptBlock::ToolUse { name, .. } = block {
                *by_tool.entry(name).or_default() += 1;
            }
        }
    }
    let total: usize = by_tool.values().sum();
    let stat = |(tool_name, calls): (&str, usize)| PerToolStat {
        tool_name: tool_name.to_owned(),
        call_count: js::count(calls),
        total_duration_ms: Number::ZERO,
        interrupted_count: Number::ZERO,
        waited_count: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
        result_tokens: None,
    };
    (total > 0).then(|| TranscriptToolCounts {
        tool_call_count: js::count(total),
        tool_breakdown: by_tool.into_iter().map(stat).collect(),
    })
}

/// `extractAntigravityUserTurn(line)`: the message a line holds, when the user sent it.
#[must_use]
pub fn extract_user_turn(line: &str) -> Option<UserTurnRecord> {
    let step = js::trim(line)
        .starts_with('{')
        .then(|| js::parse_object(js::trim(line)))??;
    let text = |name: &str| step.get(name).and_then(Value::as_str);
    if text("type") != Some("USER_INPUT") {
        return None;
    }
    Some(UserTurnRecord {
        text: extract_user_request_text(text("content")?),
        timestamp_ms: text("created_at").and_then(js::parse_date),
    })
}

/// `createAntigravityInjectionVerifier(transcriptPath)`: whether agy took this text as a message since it was sent.
#[must_use]
pub fn was_submitted(
    cache: &TranscriptTailCache,
    disk: &dyn Disk,
    path: &str,
    text: &str,
    sent_at_ms: f64,
) -> bool {
    let since = sent_at_ms - TRANSCRIPT_TIMESTAMP_SLACK_MS;
    scan_for_submitted_text(cache, disk, path, text, since, extract_user_turn)
}
