//! The tokens and the tool calls of a whole conversation.

use std::collections::HashSet;
use std::ops::ControlFlow;

use indexmap::IndexMap;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_shared_types::{Number, PerToolStat, TranscriptToolCounts, TranscriptUsage};

use super::wire::parse_record_time;
use crate::Machine;
use crate::json::{Record, count, filled_text, number, object, text};

/// `kimiTranscriptUsage(filePath)`. `None` when the file cannot be read to its end, or tells no usage.
#[must_use]
pub fn kimi_transcript_usage(machine: &Machine, path: &str) -> Option<TranscriptUsage> {
    let (mut input_tokens, mut output_tokens) = (0.0, 0.0);
    let mut has_usage = false;
    let read_whole_file = stream_jsonl_records(&*machine.disk, path, |record, _| {
        if let Some(event) = loop_event_of(&record, "step.end")
            && let Some(usage) = object(event, "usage")
        {
            input_tokens += count(usage, "inputOther")
                + count(usage, "inputCacheRead")
                + count(usage, "inputCacheCreation");
            output_tokens += count(usage, "output");
            has_usage = true;
        }
        ControlFlow::Continue(())
    });
    (read_whole_file && has_usage).then(|| TranscriptUsage {
        input_tokens: Number::new(input_tokens),
        output_tokens: Number::new(output_tokens),
    })
}

/// `kimiTranscriptToolCounts(filePath, window)`: the calls from `since_ms` on and before `until_ms`. A call with no
/// time counts when the window has no end.
#[must_use]
pub fn kimi_transcript_tool_counts(
    machine: &Machine,
    path: &str,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> Option<TranscriptToolCounts> {
    let limit = |ms: i64| ms as f64;
    let in_window = |time: Option<Number>| match time {
        None => until_ms.is_none(),
        Some(time) => {
            since_ms.is_none_or(|since| time.get() >= limit(since))
                && until_ms.is_none_or(|until| time.get() < limit(until))
        }
    };
    let mut seen_ids = HashSet::new();
    let mut counts: IndexMap<String, u32> = IndexMap::new();
    let read_whole_file = stream_jsonl_records(&*machine.disk, path, |record, _| {
        let Some(event) = loop_event_of(&record, "tool.call") else {
            return ControlFlow::Continue(());
        };
        let time = number(&record, "time").filter(|time| *time > 0.0);
        let time = time.map(|_| parse_record_time(record.get("time"), &*machine.clock));
        let is_new = |id: &str| seen_ids.insert(id.to_owned());
        if in_window(time) && filled_text(event, "toolCallId").is_none_or(is_new) {
            let name = filled_text(event, "name").unwrap_or("tool");
            *counts.entry(name.to_owned()).or_default() += 1;
        }
        ControlFlow::Continue(())
    });
    if !read_whole_file || counts.is_empty() {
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

/// The event of a step or a tool, when it is of this kind.
pub(super) fn loop_event_of<'record>(record: &'record Record, kind: &str) -> Option<&'record Record> {
    if text(record, "type") != Some("context.append_loop_event") {
        return None;
    }
    object(record, "event").filter(|event| text(event, "type") == Some(kind))
}
