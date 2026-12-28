//! OpenCode's messages as entries: `v2-messages.ts`, and the half of `transcript-parser.ts` that reads no database.
//!
//! OpenCode 1 keeps a message and its parts apart, and its server answers them together. OpenCode 2 keeps one record
//! with the parts in it, and since 2.4 some of them beside it. Everything is brought into the shape of the first
//! server's answer.

use std::collections::HashMap;

use kangentic_shared_domain::js::stringify_pretty;
use kangentic_shared_types::{Number, TranscriptBlock, TranscriptEntry, TranscriptTurnUsage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::js::{self, Record, text_of};

/// `OpenCodeRemoteMessageEntry`: a message and its parts, as OpenCode 1's server answers them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenCodeRemoteMessageEntry {
    pub info: Record,
    pub parts: Vec<Value>,
}

/// `openCodeV2MessageEntry(id, type, createdMs, data)`. `None` for a record that is no part of the conversation.
#[must_use]
pub fn open_code_v2_message_entry(
    id: &str,
    kind: &str,
    created_ms: Number,
    data: &Record,
) -> Option<OpenCodeRemoteMessageEntry> {
    let mut info = Record::new();
    info.insert("id".to_owned(), id.into());
    info.insert("role".to_owned(), kind.into());
    info.insert("time".to_owned(), json!({ "created": created_ms }));
    match kind {
        "user" => {
            let text = js::full_text(data.get("text"));
            let part = text.map(|text| json!({ "type": "text", "text": text }));
            Some(OpenCodeRemoteMessageEntry {
                info,
                parts: part.into_iter().collect(),
            })
        }
        "assistant" => {
            if let Some(model) = js::full_text(js::record(data, "model").get("id")) {
                info.insert("modelID".to_owned(), model.into());
            }
            if let Some(tokens) = data.get("tokens").filter(|tokens| tokens.is_object()) {
                info.insert("tokens".to_owned(), tokens.clone());
            }
            let content = data.get("content").and_then(Value::as_array);
            let blocks = content.into_iter().flatten().filter_map(Value::as_object);
            Some(OpenCodeRemoteMessageEntry {
                info,
                parts: blocks.filter_map(v2_part).collect(),
            })
        }
        _ => None,
    }
}

fn v2_part(block: &Record) -> Option<Value> {
    match text_of(block, "type")? {
        kind @ ("text" | "reasoning") => {
            Some(json!({ "type": kind, "text": text_of(block, "text")? }))
        }
        "tool" => {
            let from = js::record(block, "state");
            let mut state = Record::new();
            let mut keep = |name: &str, value: Option<Value>| {
                if let Some(value) = value {
                    state.insert(name.to_owned(), value);
                }
            };
            let error = js::record(from, "error")
                .get("message")
                .and_then(Value::as_str);
            let output = content_text(from.get("content")).or_else(|| error.map(str::to_owned));
            keep("input", from.get("input").cloned());
            keep(
                "output",
                output
                    .map(Value::String)
                    .or_else(|| from.get("output").cloned()),
            );
            keep("status", text_of(from, "status").map(Value::from));
            Some(json!({
                "type": "tool",
                "callID": text_of(block, "id").unwrap_or_default(),
                "tool": text_of(block, "name").unwrap_or("tool"),
                "state": state,
            }))
        }
        _ => None,
    }
}

/// `None` with no text block at all, and an empty text with an empty one.
fn content_text(content: Option<&Value>) -> Option<String> {
    let blocks = content?.as_array()?.iter().filter_map(Value::as_object);
    let texts: Vec<&str> = blocks
        .filter(|block| text_of(block, "type") == Some("text"))
        .filter_map(|block| text_of(block, "text"))
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n"))
}

/// One record of the table `session_message`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenCodeV2MessageRow {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub time_created: Number,
    pub data: String,
}

/// One record of the table `session_part`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenCodeV2PartRow {
    pub message_id: String,
    pub ordinal: Number,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: String,
}

fn by_ordinal(left: &OpenCodeV2PartRow, right: &OpenCodeV2PartRow) -> std::cmp::Ordering {
    left.ordinal.get().total_cmp(&right.ordinal.get())
}

/// `foldOpenCodeV2Parts(type, data, partRows)`: an answer's own parts come before the ones still in its record.
#[must_use]
pub fn fold_open_code_v2_parts(
    kind: &str,
    mut data: Record,
    part_rows: &[OpenCodeV2PartRow],
) -> Record {
    if kind != "assistant" || part_rows.is_empty() {
        return data;
    }
    let mut part_rows: Vec<&OpenCodeV2PartRow> = part_rows.iter().collect();
    part_rows.sort_by(|left, right| by_ordinal(left, right));
    let folded = part_rows.into_iter().filter_map(|row| {
        let mut part = parse_json_record(&row.data)?;
        part.insert("type".to_owned(), row.kind.as_str().into());
        Some(Value::Object(part))
    });
    let mut content: Vec<Value> = folded.collect();
    if let Some(Value::Array(inline)) = data.get_mut("content") {
        content.append(inline);
    }
    data.insert("content".to_owned(), content.into());
    data
}

/// The parts of each message, by the message's id.
pub type OpenCodeV2Parts = HashMap<String, Vec<OpenCodeV2PartRow>>;

/// `groupOpenCodeV2Parts(rows)`
#[must_use]
pub fn group_open_code_v2_parts(
    rows: impl IntoIterator<Item = OpenCodeV2PartRow>,
) -> OpenCodeV2Parts {
    let mut by_message = OpenCodeV2Parts::new();
    for row in rows {
        by_message
            .entry(row.message_id.clone())
            .or_default()
            .push(row);
    }
    by_message
        .values_mut()
        .for_each(|group| group.sort_by(by_ordinal));
    by_message
}

/// `openCodeV2RowEntries(rows, partsByMessage)`. A row that is not JSON is left out.
#[must_use]
pub fn open_code_v2_row_entries(
    rows: &[OpenCodeV2MessageRow],
    parts_by_message: &OpenCodeV2Parts,
) -> Vec<OpenCodeRemoteMessageEntry> {
    let entries = rows.iter().filter_map(|row| {
        let parts = parts_by_message.get(&row.id).map_or(&[][..], Vec::as_slice);
        let data = fold_open_code_v2_parts(&row.kind, parse_json_record(&row.data)?, parts);
        open_code_v2_message_entry(&row.id, &row.kind, row.time_created, &data)
    });
    entries.collect()
}

/// `openCodeV2CreatedMs(data, fallback)`
#[must_use]
pub fn open_code_v2_created_ms(data: &Record, fallback: Number) -> Number {
    js::number(js::record(data, "time").get("created")).unwrap_or(fallback)
}

/// `parseJsonRecord(data)`
pub(crate) fn parse_json_record(data: &str) -> Option<Record> {
    match js::parse_json(data)? {
        Value::Object(record) => Some(record),
        _ => None,
    }
}

/// `openCodeTurnUsage(tokens)`
#[must_use]
pub fn open_code_turn_usage(tokens: Option<&Value>) -> Option<TranscriptTurnUsage> {
    let tokens = tokens?.as_object()?;
    let cache = js::record(tokens, "cache");
    let count = |record: &Record, name| js::positive_number(record.get(name));
    Some(TranscriptTurnUsage {
        input_tokens: Number::new(count(tokens, "input")),
        output_tokens: Number::new(count(tokens, "output") + count(tokens, "reasoning")),
        cache_creation_input_tokens: Number::new(count(cache, "write")),
        cache_read_input_tokens: Number::new(count(cache, "read")),
    })
}

/// One record of OpenCode 1's table `message`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenCodeMessageRow {
    pub id: String,
    pub time_created: Number,
    pub data: String,
}

/// One record of OpenCode 1's table `part`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenCodePartRow {
    pub message_id: String,
    pub data: String,
}

/// `mapOpenCodeRows(messageRows, partRows)`
#[must_use]
pub fn map_open_code_rows(
    message_rows: &[OpenCodeMessageRow],
    part_rows: &[OpenCodePartRow],
) -> Vec<TranscriptEntry> {
    let mut parts_by_message: HashMap<&str, Vec<Value>> = HashMap::new();
    for row in part_rows {
        if let Some(part) = parse_json_record(&row.data) {
            let parts = parts_by_message.entry(&row.message_id).or_default();
            parts.push(Value::Object(part));
        }
    }
    let entries = message_rows.iter().filter_map(|row| {
        let message = parse_json_record(&row.data)?;
        let parts = parts_by_message.get(row.id.as_str());
        let parts = parts.map_or(&[][..], Vec::as_slice);
        Some(message_entries(&row.id, row.time_created, &message, parts))
    });
    entries.flatten().collect()
}

/// `mapOpenCodeRemoteEntries(messages)`. `now_ms` is the time of a message that has none.
#[must_use]
pub fn map_open_code_remote_entries(
    messages: &[OpenCodeRemoteMessageEntry],
    now_ms: Number,
) -> Vec<TranscriptEntry> {
    let entries = messages
        .iter()
        .filter_map(|OpenCodeRemoteMessageEntry { info, parts }| {
            let created = open_code_v2_created_ms(info, now_ms);
            Some(message_entries(text_of(info, "id")?, created, info, parts))
        });
    entries.flatten().collect()
}

/// What one message shows: the person's text, or the answer and then the result of each tool it used.
fn message_entries(
    uuid: &str,
    ts: Number,
    message: &Record,
    parts: &[Value],
) -> Vec<TranscriptEntry> {
    let parts = parts.iter().filter_map(Value::as_object);
    match text_of(message, "role") {
        Some("user") => {
            let texts = parts.filter(|part| text_of(part, "type") == Some("text"));
            let text: String = texts.filter_map(|part| text_of(part, "text")).collect();
            let text = js::trim(&text);
            let entry = (!text.is_empty()).then(|| TranscriptEntry::User {
                uuid: uuid.to_owned(),
                ts,
                ts_precision: None,
                text: text.to_owned(),
                origin: None,
                interrupt: None,
            });
            entry.into_iter().collect()
        }
        Some("assistant") => answer_entries(uuid, ts, message, parts),
        _ => Vec::new(),
    }
}

fn answer_entries<'part>(
    uuid: &str,
    ts: Number,
    message: &Record,
    parts: impl Iterator<Item = &'part Record>,
) -> Vec<TranscriptEntry> {
    let mut blocks = Vec::new();
    let mut results = Vec::new();
    let shown = |part: &Record| {
        let text = text_of(part, "text").filter(|text| !js::trim(text).is_empty());
        text.map(str::to_owned)
    };
    for part in parts {
        match text_of(part, "type") {
            Some("text") => blocks.extend(shown(part).map(|text| TranscriptBlock::Text { text })),
            Some("reasoning") => {
                blocks.extend(shown(part).map(|text| TranscriptBlock::Thinking { text }))
            }
            Some("tool") => {
                let id = text_of(part, "callID").unwrap_or_default();
                let state = js::record(part, "state");
                blocks.push(TranscriptBlock::ToolUse {
                    id: id.to_owned(),
                    name: text_of(part, "tool").unwrap_or("tool").to_owned(),
                    input: state.get("input").cloned().unwrap_or_default(),
                    asks_user: None,
                });
                results.push(TranscriptEntry::ToolResult {
                    uuid: uuid.to_owned(),
                    ts,
                    ts_precision: None,
                    tool_use_id: id.to_owned(),
                    content: output_text(state.get("output")),
                    is_error: Some(text_of(state, "status") == Some("error")),
                    approval: None,
                    plan: None,
                    answers: None,
                    origin: None,
                });
            }
            _ => {}
        }
    }
    let answer = (!blocks.is_empty()).then(|| TranscriptEntry::Assistant {
        uuid: uuid.to_owned(),
        ts,
        ts_precision: None,
        model: text_of(message, "modelID").map(str::to_owned),
        agent_name: None,
        usage: open_code_turn_usage(message.get("tokens")),
        blocks,
        origin: None,
    });
    answer.into_iter().chain(results).collect()
}

/// `stringifyOutput(value)`
fn output_text(output: Option<&Value>) -> String {
    match output {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(value) => stringify_pretty(value),
    }
}
