//! How often each tool was called in a conversation.

use indexmap::IndexMap;
use kangentic_shared_types::{Number, PerToolStat, TranscriptToolCounts};

/// The tools with the most calls first, and those with as many in the order they were first called. `None` for a
/// conversation without calls.
pub(crate) fn tool_counts(mut counts: IndexMap<String, u32>) -> Option<TranscriptToolCounts> {
    if counts.is_empty() {
        return None;
    }
    counts.sort_by(|_, first, _, second| second.cmp(first));
    let stat = |(tool_name, calls): (String, u32)| PerToolStat {
        tool_name,
        call_count: Number::new(calls.into()),
        total_duration_ms: Number::ZERO,
        interrupted_count: Number::ZERO,
        waited_count: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
        result_tokens: None,
    };
    Some(TranscriptToolCounts {
        tool_call_count: Number::new(counts.values().sum::<u32>().into()),
        tool_breakdown: counts.into_iter().map(stat).collect(),
    })
}
