//! Adds up the tool calls of several runs.

use indexmap::IndexMap;
use kangentic_i18n::compare_text;
use kangentic_shared_types::{Number, PerToolStat};
use serde::{Deserialize, Serialize};

/// How many tool calls a task made, and which.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallTotals {
    pub tool_call_count: Number,
    pub tool_breakdown: Vec<PerToolStat>,
}

/// One row for each tool, most calls first and then by name. An optional sum stays missing when no row
/// had it.
#[must_use]
pub fn merge_tool_breakdowns(groups: &[Vec<PerToolStat>]) -> Vec<PerToolStat> {
    let mut by_tool: IndexMap<&str, PerToolStat> = IndexMap::new();
    for row in groups.iter().flatten() {
        let Some(merged) = by_tool.get_mut(row.tool_name.as_str()) else {
            by_tool.insert(&row.tool_name, row.clone());
            continue;
        };
        merged.call_count += row.call_count;
        merged.interrupted_count += row.interrupted_count;
        merged.total_duration_ms += row.total_duration_ms;
        for (sum, value) in [
            (&mut merged.waited_count, row.waited_count),
            (&mut merged.cost_usd, row.cost_usd),
            (&mut merged.input_tokens, row.input_tokens),
            (&mut merged.output_tokens, row.output_tokens),
            (&mut merged.result_tokens, row.result_tokens),
        ] {
            if let Some(value) = value {
                *sum = Some(sum.unwrap_or(Number::ZERO) + value);
            }
        }
    }
    let mut rows: Vec<PerToolStat> = by_tool.into_values().collect();
    sort_by_calls(&mut rows);
    rows
}

/// Most calls first, then by name.
pub(crate) fn sort_by_calls(rows: &mut [PerToolStat]) {
    rows.sort_by(|left, right| {
        right
            .call_count
            .get()
            .total_cmp(&left.call_count.get())
            .then_with(|| compare_text(&left.tool_name, &right.tool_name))
    });
}

/// The tokens each tool's results took, over all groups, or `None` when no group has any.
#[must_use]
pub fn sum_tool_result_tokens(
    groups: &[Option<IndexMap<String, Number>>],
) -> Option<IndexMap<String, Number>> {
    if groups.iter().all(Option::is_none) {
        return None;
    }
    let mut by_tool: IndexMap<String, Number> = IndexMap::new();
    for (tool_name, result_tokens) in groups.iter().flatten().flatten() {
        *by_tool.entry(tool_name.clone()).or_insert(Number::ZERO) += *result_tokens;
    }
    Some(by_tool)
}
