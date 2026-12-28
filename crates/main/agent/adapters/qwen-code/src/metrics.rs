//! `transcript-metrics.ts`: what a conversation cost, and what its tools were called for.

use std::ops::ControlFlow;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_launch::conversation::{
    CallWindow, ToolCallCursor, ToolCallCursors, ToolCallEntry, stream_jsonl_records,
    tool_call_timestamp_ms,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{Number, TranscriptToolCounts, TranscriptUsage};
use serde_json::Value;

use super::transcript::{function_response_text, parts_of, turn_usage};
use crate::js;

const UNITS_PER_TOKEN: usize = 4;

/// `parseQwenTranscriptUsage(filePath)`: `None` when the file was not read to its end, or holds no answer. Of a
/// record that was written twice, the later line counts.
#[must_use]
pub fn transcript_usage(disk: &dyn Disk, path: &str) -> Option<TranscriptUsage> {
    let mut by_record: IndexMap<String, (f64, f64)> = IndexMap::new();
    let mut without_id = 0;
    let is_whole = stream_jsonl_records(disk, path, |record, _| {
        if record.get("type").and_then(Value::as_str) != Some("assistant") {
            return ControlFlow::Continue(());
        }
        if let Some(usage) = turn_usage(record.get("usageMetadata")) {
            let id = js::full_text(record.get("uuid")).map_or_else(
                || {
                    without_id += 1;
                    format!("line-{}", without_id - 1)
                },
                str::to_owned,
            );
            let read = usage.input_tokens.get()
                + usage.cache_read_input_tokens.get()
                + usage.cache_creation_input_tokens.get();
            by_record.insert(id, (read, usage.output_tokens.get()));
        }
        ControlFlow::Continue(())
    });
    if !is_whole || by_record.is_empty() {
        return None;
    }
    let sum = |(input, output), &(read, written): &(f64, f64)| (input + read, output + written);
    let (input, output) = by_record.values().fold((0.0, 0.0), sum);
    Some(TranscriptUsage {
        input_tokens: Number::new(input),
        output_tokens: Number::new(output),
    })
}

/// The tool calls of the conversations that are open. The app has one.
pub struct ToolCalls(ToolCallCursors);

impl Default for ToolCalls {
    fn default() -> Self {
        Self(ToolCallCursors::new(apply_line))
    }
}

impl ToolCalls {
    /// `parseQwenTranscriptToolCounts(filePath, sinceMs, untilMs)`
    #[must_use]
    pub fn counts(
        &self,
        disk: &dyn Disk,
        path: &str,
        window: CallWindow,
    ) -> Option<TranscriptToolCounts> {
        self.0
            .read(disk, path, |cursor| cursor.tool_counts_in(window))
    }

    /// `parseQwenTranscriptToolResultTokens(filePath, sinceMs, untilMs)`: an estimate for each tool.
    #[must_use]
    pub fn result_tokens(
        &self,
        disk: &dyn Disk,
        path: &str,
        window: CallWindow,
    ) -> Option<IndexMap<String, Number>> {
        self.0
            .read(disk, path, |cursor| Some(cursor.result_tokens_in(window)))
    }
}

/// `applyToolCallLine(cursor, line)`
fn apply_line(cursor: &mut ToolCallCursor, line: &str) {
    let may_hold_call = line.contains("\"functionCall\"");
    if !may_hold_call && !line.contains("\"functionResponse\"") {
        return;
    }
    let Some(record) = js::parse_object(line) else {
        return;
    };
    let members = |name| {
        let parts = parts_of(&record).into_iter().flatten();
        parts.filter_map(move |part| part.get(name)?.as_object())
    };
    match record.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            let timestamp_ms = tool_call_timestamp_ms(record.get("timestamp"), &TimeZone::system());
            for call in members("functionCall") {
                let entry = ToolCallEntry {
                    timestamp_ms,
                    tool_name: js::full_text(call.get("name")).unwrap_or("tool").to_owned(),
                    result_tokens: None,
                    extra: (),
                };
                let id = call.get("id").and_then(Value::as_str).unwrap_or_default();
                cursor.add(id, entry);
            }
        }
        Some("tool_result" | "user") => {
            for response in members("functionResponse") {
                let id = response.get("id").and_then(Value::as_str);
                let Some(call) = id.and_then(|id| cursor.call_mut(id)) else {
                    continue;
                };
                // The first answer to a call counts.
                if call.result_tokens.is_none() {
                    let text = function_response_text(response.get("response"));
                    let units = kangentic_shared_domain::js::length(&text);
                    call.result_tokens = Some(js::count(units.div_ceil(UNITS_PER_TOKEN)));
                }
            }
        }
        _ => {}
    }
}
