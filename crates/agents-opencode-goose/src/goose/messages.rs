//! The first half of `transcript-parser.ts`: Goose's messages as entries, and the count of its tool calls.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_shared_types::{
    Number, PerToolStat, TranscriptBlock, TranscriptEntry, TranscriptEntryOrigin, TranscriptToolCounts,
};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::js;

const MILLISECOND_TIMESTAMP_THRESHOLD: f64 = 10_000_000_000.0;

/// `gooseTimestampMs(createdTimestamp)`: an older Goose wrote seconds.
#[must_use]
pub fn goose_timestamp_ms(created_timestamp: Number) -> Number {
    if created_timestamp.get() > MILLISECOND_TIMESTAMP_THRESHOLD {
        created_timestamp
    } else {
        Number::new(created_timestamp.get() * 1000.0)
    }
}

/// One message as Goose keeps it.
#[derive(Debug, Clone, Deserialize)]
pub struct GooseMessageRow {
    pub id: i64,
    pub role: String,
    pub content_json: String,
    pub created_timestamp: Number,
    #[serde(default)]
    pub metadata_json: Option<String>,
}

impl GooseMessageRow {
    fn is_user_visible(&self) -> bool {
        let metadata = self.metadata_json.as_deref().and_then(js::parse_json);
        metadata.is_none_or(|metadata| metadata.get("userVisible") != Some(&Value::Bool(false)))
    }
}

fn content_blocks(content_json: &str) -> Vec<Map<String, Value>> {
    let Some(Value::Array(blocks)) = js::parse_json(content_json) else {
        return Vec::new();
    };
    let records = blocks.into_iter().filter_map(|block| match block {
        Value::Object(block) => Some(block),
        _ => None,
    });
    records.collect()
}

fn text_of<'block>(block: &'block Map<String, Value>, name: &str) -> Option<&'block str> {
    block.get(name).and_then(Value::as_str)
}

fn tool_name(block: &Map<String, Value>) -> &str {
    let value = js::record(js::record(block, "toolCall"), "value");
    js::full_text(value.get("name")).unwrap_or("tool")
}

fn tool_input(block: &Map<String, Value>) -> Value {
    let value = js::record(js::record(block, "toolCall"), "value");
    let arguments = value.get("arguments").filter(|arguments| !arguments.is_null());
    arguments.cloned().unwrap_or_else(|| Value::Object(Map::new()))
}

struct ToolResult {
    content: String,
    is_error: bool,
}

fn tool_result(block: &Map<String, Value>) -> ToolResult {
    let result = js::record(block, "toolResult");
    if text_of(result, "status") == Some("error") {
        return ToolResult {
            content: text_of(result, "error").unwrap_or("Tool call failed").to_owned(),
            is_error: true,
        };
    }
    // An older Goose stored the parts without the object around them.
    let (parts, is_error) = match result.get("value") {
        Some(Value::Array(parts)) => (Some(parts), false),
        Some(Value::Object(value)) => (
            value.get("content").and_then(Value::as_array),
            value.get("isError") == Some(&Value::Bool(true)),
        ),
        _ => (None, false),
    };
    let parts = parts.into_iter().flatten().filter_map(Value::as_object);
    let texts = parts
        .filter(|part| text_of(part, "type") == Some("text"))
        .filter_map(|part| text_of(part, "text"));
    ToolResult {
        content: texts.collect::<Vec<_>>().join("\n"),
        is_error,
    }
}

/// Where the rows' entries come from.
#[derive(Default)]
pub struct MapGooseRowsOptions<'a> {
    pub model: Option<&'a str>,
    /// The conversation, and where each of its rows starts.
    pub origin: Option<(&'a str, &'a HashMap<i64, u64>)>,
}

/// `mapGooseRows(rows, options)`. It leaves out what Goose keeps from the user, and blocks the app has no row for.
#[must_use]
pub fn map_goose_rows(rows: &[GooseMessageRow], options: &MapGooseRowsOptions<'_>) -> Vec<TranscriptEntry> {
    let mut entries = Vec::new();
    for row in rows.iter().filter(|row| row.is_user_visible()) {
        let origin = options.origin.and_then(|(conversation_id, positions)| {
            Some(TranscriptEntryOrigin {
                conversation_id: conversation_id.to_owned(),
                position: Number::from(*positions.get(&row.id)?),
            })
        });
        match row.role.as_str() {
            "user" => map_user_row(row, origin.as_ref(), &mut entries),
            "assistant" => entries.extend(map_assistant_row(row, origin, options.model)),
            _ => {}
        }
    }
    entries
}

fn map_user_row(
    row: &GooseMessageRow,
    origin: Option<&TranscriptEntryOrigin>,
    entries: &mut Vec<TranscriptEntry>,
) {
    let uuid = format!("goose:{}", row.id);
    let ts = goose_timestamp_ms(row.created_timestamp);
    let blocks = content_blocks(&row.content_json);
    let texts = blocks
        .iter()
        .filter(|block| text_of(block, "type") == Some("text"))
        .filter_map(|block| text_of(block, "text"));
    let text = texts.collect::<String>();
    let text = js::trim(&text);
    if !text.is_empty() {
        entries.push(TranscriptEntry::User {
            uuid: uuid.clone(),
            ts,
            ts_precision: None,
            text: text.to_owned(),
            origin: origin.cloned(),
            interrupt: None,
        });
    }
    let responses = blocks
        .iter()
        .filter(|block| text_of(block, "type") == Some("toolResponse"));
    entries.extend(responses.filter_map(|block| {
        let id = text_of(block, "id")?;
        let ToolResult { content, is_error } = tool_result(block);
        Some(TranscriptEntry::ToolResult {
            uuid: format!("{uuid}:{id}"),
            ts,
            ts_precision: None,
            tool_use_id: id.to_owned(),
            content,
            is_error: Some(is_error),
            approval: None,
            plan: None,
            answers: None,
            origin: origin.cloned(),
        })
    }));
}

fn map_assistant_row(
    row: &GooseMessageRow,
    origin: Option<TranscriptEntryOrigin>,
    model: Option<&str>,
) -> Option<TranscriptEntry> {
    let shown = |text: &str| (!js::trim(text).is_empty()).then(|| text.to_owned());
    let blocks: Vec<TranscriptBlock> = content_blocks(&row.content_json)
        .iter()
        .filter_map(|block| match text_of(block, "type")? {
            "text" => shown(text_of(block, "text")?).map(|text| TranscriptBlock::Text { text }),
            "thinking" => shown(text_of(block, "thinking")?).map(|text| TranscriptBlock::Thinking { text }),
            // An older Goose stored its thinking so.
            "reasoning" => shown(text_of(block, "text")?).map(|text| TranscriptBlock::Thinking { text }),
            "toolRequest" => Some(TranscriptBlock::ToolUse {
                id: text_of(block, "id")?.to_owned(),
                name: tool_name(block).to_owned(),
                input: tool_input(block),
                asks_user: None,
            }),
            _ => None,
        })
        .collect();
    (!blocks.is_empty()).then(|| TranscriptEntry::Assistant {
        uuid: format!("goose:{}", row.id),
        ts: goose_timestamp_ms(row.created_timestamp),
        ts_precision: None,
        model: model.filter(|model| !model.is_empty()).map(str::to_owned),
        agent_name: None,
        usage: None,
        blocks,
        origin,
    })
}

/// The time a count is about: from `since_ms`, and before `until_ms`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TimeWindow {
    pub since_ms: Option<Number>,
    pub until_ms: Option<Number>,
}

impl TimeWindow {
    pub(crate) fn holds(self, time: Number) -> bool {
        self.since_ms.is_none_or(|since| time >= since) && self.until_ms.is_none_or(|until| time < until)
    }
}

/// The calls of each tool, in the order the tools were first used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCallTally {
    pub call_count_by_tool: IndexMap<String, u32>,
    /// An estimate: a quarter of the text's length.
    pub result_tokens_by_tool: IndexMap<String, Number>,
}

/// `Math.ceil(text.length / 4)`
fn estimate_tokens(text: &str) -> Number {
    Number::from(js::length(text).div_ceil(4) as u64)
}

/// `tallyToolRows(rows, sinceMs, untilMs)`. A call that is in two rows counts once, and a result counts for the
/// window it came in, even when its call was before that.
#[must_use]
pub fn tally_tool_rows<'row>(
    rows: impl IntoIterator<Item = (&'row str, Number)>,
    window: TimeWindow,
) -> ToolCallTally {
    let mut tool_by_id: HashMap<String, String> = HashMap::new();
    let mut counted: HashSet<String> = HashSet::new();
    let mut tally = ToolCallTally::default();
    for (content_json, created_timestamp) in rows {
        let in_window = window.holds(goose_timestamp_ms(created_timestamp));
        for block in content_blocks(content_json) {
            let Some(id) = text_of(&block, "id") else { continue };
            match text_of(&block, "type") {
                Some("toolRequest") => {
                    let named = tool_by_id.entry(id.to_owned());
                    let name = named.or_insert_with(|| tool_name(&block).to_owned());
                    if in_window && counted.insert(id.to_owned()) {
                        *tally.call_count_by_tool.entry(name.clone()).or_default() += 1;
                    }
                }
                Some("toolResponse") if in_window => {
                    if let Some(name) = tool_by_id.get(id) {
                        let tokens = tally.result_tokens_by_tool.entry(name.clone()).or_default();
                        *tokens += estimate_tokens(&tool_result(&block).content);
                    }
                }
                _ => {}
            }
        }
    }
    tally
}

impl ToolCallTally {
    /// `toolCountsOf(tally)`. `None` with no call.
    #[must_use]
    pub fn counts(&self) -> Option<TranscriptToolCounts> {
        if self.call_count_by_tool.is_empty() {
            return None;
        }
        let breakdown = self.call_count_by_tool.iter().map(|(name, count)| PerToolStat {
            tool_name: name.clone(),
            call_count: Number::from(*count),
            total_duration_ms: Number::ZERO,
            interrupted_count: Number::ZERO,
            waited_count: None,
            cost_usd: None,
            input_tokens: None,
            output_tokens: None,
            result_tokens: self.result_tokens_by_tool.get(name).copied(),
        });
        Some(TranscriptToolCounts {
            tool_call_count: Number::from(self.call_count_by_tool.values().sum::<u32>()),
            tool_breakdown: breakdown.collect(),
        })
    }
}
