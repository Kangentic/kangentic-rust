//! How often a session used each tool, which its row keeps as JSON.

use std::collections::HashMap;

use kangentic_shared_types::{Number, PerToolStat};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::js::parse_json;

/// `mergeToolBreakdowns(groups)`: the rows of several sessions as one row for each tool.
pub type MergeToolBreakdowns<'a> = &'a dyn Fn(Vec<Vec<PerToolStat>>) -> Vec<PerToolStat>;

/// The tool calls of several sessions together.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallTotals {
    pub tool_call_count: Number,
    pub tool_breakdown: Vec<PerToolStat>,
}

/// Reads a stored breakdown. A row that is not one is left out, and a text that is no list is empty.
#[must_use]
pub fn parse_tool_breakdown(raw: Option<&str>) -> Vec<PerToolStat> {
    let Some(Ok(Value::Array(rows))) = raw.map(parse_json) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter(is_per_tool_stat)
        .filter_map(|row| serde_json::from_value(row).ok())
        .collect()
}

fn is_per_tool_stat(row: &Value) -> bool {
    let is_number = |name: &str| row.get(name).is_some_and(Value::is_number);
    let is_number_or_missing = |name: &str| row.get(name).is_none_or(Value::is_number);
    row.get("toolName").is_some_and(Value::is_string)
        && ["callCount", "totalDurationMs", "interruptedCount"]
            .into_iter()
            .all(is_number)
        && [
            "waitedCount",
            "costUsd",
            "inputTokens",
            "outputTokens",
            "resultTokens",
        ]
        .into_iter()
        .all(is_number_or_missing)
}

/// A stored breakdown that is changed and written back. Its rows stay JSON, so a member this version does not
/// know is kept.
pub(crate) struct StoredBreakdown(Vec<Map<String, Value>>);

impl StoredBreakdown {
    /// `None` when the text is not a list of rows that are all well formed.
    pub(crate) fn read(raw: &str) -> Option<Self> {
        let rows: Vec<Value> = parse_json(raw).ok()?;
        if rows.is_empty() || !rows.iter().all(is_per_tool_stat) {
            return None;
        }
        let rows = rows.into_iter().filter_map(|row| match row {
            Value::Object(members) => Some(members),
            _ => None,
        });
        Some(Self(rows.collect()))
    }

    pub(crate) fn to_text(&self) -> serde_json::Result<String> {
        serde_json::to_string(&self.0)
    }

    /// Sets the tokens of each tool's results. Answers whether any changed.
    pub(crate) fn set_result_tokens(&mut self, by_tool: &HashMap<String, Number>) -> bool {
        let mut changed = false;
        for row in &mut self.0 {
            let Some(tokens) = text(row, "toolName").and_then(|tool| by_tool.get(tool)) else {
                continue;
            };
            if number(row, "resultTokens") != Some(*tokens) {
                set_number(row, "resultTokens", *tokens);
                changed = true;
            }
        }
        changed
    }

    /// Takes the times from `replayed` for each tool whose calls are the same there. Answers whether any
    /// changed.
    pub(crate) fn set_durations(&mut self, replayed: &[PerToolStat]) -> bool {
        // Of two rows for one tool, the last counts.
        let by_tool: HashMap<&str, &PerToolStat> = replayed
            .iter()
            .map(|stat| (stat.tool_name.as_str(), stat))
            .collect();
        let mut changed = false;
        for row in &mut self.0 {
            let Some(replayed) = text(row, "toolName").and_then(|tool| by_tool.get(tool)) else {
                continue;
            };
            if number(row, "callCount") != Some(replayed.call_count)
                || number(row, "interruptedCount") != Some(replayed.interrupted_count)
                || (number(row, "totalDurationMs") == Some(replayed.total_duration_ms)
                    && number(row, "waitedCount") == replayed.waited_count)
            {
                continue;
            }
            set_number(row, "totalDurationMs", replayed.total_duration_ms);
            match replayed.waited_count {
                Some(waited) => set_number(row, "waitedCount", waited),
                None => {
                    row.shift_remove("waitedCount");
                }
            }
            changed = true;
        }
        changed
    }
}

fn text<'a>(row: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    row.get(name)?.as_str()
}

fn number(row: &Map<String, Value>, name: &str) -> Option<Number> {
    row.get(name)?.as_f64().map(Number::new)
}

fn set_number(row: &mut Map<String, Value>, name: &str, value: Number) {
    row.insert(name.to_owned(), serde_json::json!(value));
}
