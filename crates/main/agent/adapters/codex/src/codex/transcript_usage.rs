//! `transcript-usage.ts`: tokens, tool calls and the size of their results, from a Codex rollout.
//!
//! A resume appends to the same rollout, so the counts can be asked for one part of its time.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::Mutex;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::conversation::{
    CallWindow, for_each_complete_line, stream_jsonl_views,
};
use kangentic_i18n::compare_text;
use kangentic_shared_domain::js;
use kangentic_shared_domain::json_view::{JsonView, RecordView, read_record};
use kangentic_shared_types::{
    Number, PerToolStat, TranscriptToolCounts, TranscriptTurnUsage, TranscriptUsage,
};
use serde_json::Value;

use crate::Machine;
use crate::json::Record;
use crate::shared::{Turns, locked};

/// How many rollouts [`CodexResultCursors`] remembers.
const RESULT_CURSOR_LIMIT: usize = 16;
/// About what one result or pending call takes up.
const RESULT_BYTES_PER_ENTRY: u64 = 128;
const RESULT_CURSOR_BYTE_BUDGET: u64 = 32 * 1024 * 1024;

/// `codexTranscriptUsage(filePath)`: what the rollout's own thread used, or `None` when the file could not be read
/// to its end or holds no usage. Reads the disk.
///
/// Each `token_usage_record` counts once per response. A rollout without them gives the last running total of its
/// `token_count` records. One that an older Codex began has both: its sum starts from the last total before the
/// first record, because the record of a response comes before the total that includes it.
#[must_use]
pub fn codex_transcript_usage(machine: &Machine, path: &str) -> Option<TranscriptUsage> {
    let mut thread_id: Option<String> = None;
    let mut seen_responses = HashSet::new();
    let mut recorded: Option<TranscriptUsage> = None;
    let mut last_total: Option<TranscriptUsage> = None;
    let is_read_whole = stream_jsonl_views(&*machine.disk, path, |line, _| {
        let Some(payload) = line.object("payload") else {
            return ControlFlow::Continue(());
        };
        match line.text("type") {
            Some("session_meta") => {
                if thread_id.is_none() {
                    thread_id = payload.text("id").map(str::to_owned);
                }
            }
            Some("token_usage_record") if belongs_to_thread(payload, thread_id.as_deref()) => {
                let is_new = payload
                    .filled_text("response_id")
                    .is_none_or(|id| seen_responses.insert(id.to_owned()));
                if let Some(usage) = payload.object("usage").filter(|_| is_new) {
                    let usage = input_and_output(usage);
                    let sum = recorded.get_or_insert_with(|| last_total.unwrap_or(NOTHING_USED));
                    sum.input_tokens += usage.input_tokens;
                    sum.output_tokens += usage.output_tokens;
                }
            }
            Some("event_msg") if payload.text("type") == Some("token_count") => {
                let total = payload
                    .object("info")
                    .and_then(|info| info.object("total_token_usage"));
                if let Some(total) = total {
                    last_total = Some(input_and_output(total));
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    });
    recorded.or(last_total).filter(|_| is_read_whole)
}

const NOTHING_USED: TranscriptUsage = TranscriptUsage {
    input_tokens: Number::ZERO,
    output_tokens: Number::ZERO,
};

fn input_and_output(usage: &RecordView<'_>) -> TranscriptUsage {
    TranscriptUsage {
        input_tokens: Number::new(number_or_zero(usage, "input_tokens")),
        output_tokens: Number::new(number_or_zero(usage, "output_tokens")),
    }
}

/// A record that names no thread is the rollout's own.
fn belongs_to_thread(payload: &RecordView<'_>, thread_id: Option<&str>) -> bool {
    match (thread_id, payload.text("thread_id")) {
        (Some(own), Some(named)) => own == named,
        _ => true,
    }
}

/// `codexHookToolName(name, namespace)`: the name a hook gives this tool, so both counts land on one row.
#[must_use]
pub fn codex_hook_tool_name(name: &str, namespace: Option<&str>) -> String {
    if matches!(name, "exec_command" | "local_shell") {
        return "Bash".to_owned();
    }
    let Some(namespace) = namespace.filter(|namespace| namespace.starts_with("mcp__")) else {
        return name.to_owned();
    };
    let server = namespace.trim_end_matches('_');
    let joined = format!("{server}__{}", name.trim_start_matches('_'));
    if joined.starts_with("mcp__") {
        joined
    } else {
        format!("mcp__{joined}")
    }
}

/// Codex runs no hook for these, so they are not counted here either.
const UNHOOKED_TOOLS: [&str; 1] = ["write_stdin"];

/// The id and the hook name of the tool call a line holds.
fn tool_call_of<'line>(line: &'line RecordView<'_>) -> Option<(&'line str, String)> {
    if line.text("type") != Some("response_item") {
        return None;
    }
    let payload = line.object("payload")?;
    let call_id = payload.filled_text("call_id")?;
    match payload.text("type")? {
        "local_shell_call" => Some((call_id, codex_hook_tool_name("local_shell", None))),
        "function_call" | "custom_tool_call" => {
            let name = payload
                .filled_text("name")
                .filter(|name| !UNHOOKED_TOOLS.contains(name))?;
            Some((
                call_id,
                codex_hook_tool_name(name, payload.filled_text("namespace")),
            ))
        }
        _ => None,
    }
}

/// The time of a line, or `None` when it has none.
fn line_time_ms(line: &RecordView<'_>, zone: &TimeZone) -> Option<f64> {
    js::parse_date(line.text("timestamp")?, zone).map(|time| time as f64)
}

/// A call with no time counts only in a window that is still open.
fn is_in_window(time_ms: Option<f64>, window: CallWindow) -> bool {
    let Some(time_ms) = time_ms else {
        return window.until_ms.is_none();
    };
    window.since_ms.is_none_or(|since| time_ms >= since)
        && window.until_ms.is_none_or(|until| time_ms < until)
}

/// `codexTranscriptToolCounts(filePath, sinceMs, untilMs)`: how often each tool was called in the window. `None`
/// when the file could not be read to its end or holds no call. Reads the disk.
#[must_use]
pub fn codex_transcript_tool_counts(
    machine: &Machine,
    path: &str,
    window: CallWindow,
) -> Option<TranscriptToolCounts> {
    let mut seen_calls = HashSet::new();
    let mut counts_by_tool: IndexMap<String, u32> = IndexMap::new();
    let is_read_whole = stream_jsonl_views(&*machine.disk, path, |line, _| {
        if let Some((call_id, tool_name)) = tool_call_of(line)
            && !seen_calls.contains(call_id)
            && is_in_window(line_time_ms(line, &machine.zone), window)
        {
            seen_calls.insert(call_id.to_owned());
            *counts_by_tool.entry(tool_name).or_default() += 1;
        }
        ControlFlow::Continue(())
    });
    if !is_read_whole || counts_by_tool.is_empty() {
        return None;
    }
    counts_by_tool.sort_by(|first_name, first, second_name, second| {
        second
            .cmp(first)
            .then_with(|| compare_text(first_name, second_name))
    });
    let tool_call_count = counts_by_tool.values().sum::<u32>().into();
    let tool_breakdown = counts_by_tool
        .into_iter()
        .map(|(tool_name, call_count)| PerToolStat {
            tool_name,
            call_count: call_count.into(),
            total_duration_ms: Number::ZERO,
            interrupted_count: Number::ZERO,
            waited_count: None,
            cost_usd: None,
            input_tokens: None,
            output_tokens: None,
            result_tokens: None,
        })
        .collect();
    Some(TranscriptToolCounts {
        tool_call_count,
        tool_breakdown,
    })
}

/// About four characters to a token. An image in an output says nothing about its tokens, so it counts none.
fn estimate_output_tokens(output: Option<&JsonView<'_>>) -> u64 {
    let estimate = |text: &str| js::length(text).div_ceil(4) as u64;
    match output {
        Some(JsonView::Text(output)) => estimate(output),
        Some(JsonView::List(items)) => items
            .iter()
            .filter_map(|item| item.as_object()?.text("text"))
            .map(estimate)
            .sum(),
        _ => 0,
    }
}

#[derive(Debug)]
struct ResultEstimate {
    tool_name: String,
    time_ms: Option<f64>,
    tokens: u64,
}

/// What the earlier reads of one rollout found.
#[derive(Debug, Default)]
struct ResultCursor {
    /// Where the next whole line starts.
    offset: u64,
    /// How large the file was. One that is smaller now was written anew.
    size: u64,
    /// The tool of each call whose output is still to come.
    call_tools: HashMap<String, String>,
    results: Vec<ResultEstimate>,
}

impl ResultCursor {
    fn bytes(&self) -> u64 {
        (self.results.len() + self.call_tools.len()) as u64 * RESULT_BYTES_PER_ENTRY
    }

    fn apply(&mut self, line: &str, zone: &TimeZone) {
        read_record(line, |record| self.apply_record(record, zone));
    }

    fn apply_record(&mut self, line: &RecordView<'_>, zone: &TimeZone) {
        if let Some((call_id, tool_name)) = tool_call_of(line) {
            self.call_tools.insert(call_id.to_owned(), tool_name);
            return;
        }
        if line.text("type") != Some("response_item") {
            return;
        }
        let Some(payload) = line.object("payload") else {
            return;
        };
        let is_output = matches!(
            payload.text("type"),
            Some("function_call_output" | "custom_tool_call_output")
        );
        let call_id = payload.filled_text("call_id").filter(|_| is_output);
        if let Some(tool_name) = call_id.and_then(|call_id| self.call_tools.remove(call_id)) {
            self.results.push(ResultEstimate {
                tool_name,
                time_ms: line_time_ms(line, zone),
                tokens: estimate_output_tokens(payload.get("output")),
            });
        }
    }
}

/// `codexTranscriptToolResultTokens`, with the cursors it keeps: a repeated question reads only what was added.
/// The app holds one.
#[derive(Debug, Default)]
pub struct CodexResultCursors {
    by_path: Mutex<IndexMap<String, ResultCursor>>,
    /// Two reads of one rollout would count its new lines twice.
    reading: Turns,
}

impl CodexResultCursors {
    /// About how many tokens the results of each tool took in the window, by the tool's name. `None` when the file
    /// cannot be read. Reads the disk.
    #[must_use]
    pub fn result_tokens(
        &self,
        machine: &Machine,
        path: &str,
        window: CallWindow,
    ) -> Option<Record> {
        self.reading.take(path, || {
            let held = locked(&self.by_path).shift_remove(path);
            // A cursor that could not be moved is dropped.
            let cursor = advanced(held.unwrap_or_default(), machine, path)?;
            let mut tokens_by_tool: IndexMap<&str, u64> = IndexMap::new();
            for result in &cursor.results {
                if is_in_window(result.time_ms, window) {
                    *tokens_by_tool.entry(&result.tool_name).or_default() += result.tokens;
                }
            }
            let tokens = tokens_by_tool
                .into_iter()
                .map(|(tool_name, tokens)| (tool_name.to_owned(), tokens.into()))
                .collect();
            let options = BoundedLruOptions {
                limit: RESULT_CURSOR_LIMIT,
                byte_budget: RESULT_CURSOR_BYTE_BUDGET,
                size_of: ResultCursor::bytes,
                // The rollout that is being watched. Without its cursor each look would read it whole.
                min_retained: 1,
            };
            touch_bounded(
                &mut locked(&self.by_path),
                path.to_owned(),
                cursor,
                &options,
            );
            Some(tokens)
        })
    }
}

/// Reads the whole lines that were added. One that is still being written waits for the next read.
fn advanced(cursor: ResultCursor, machine: &Machine, path: &str) -> Option<ResultCursor> {
    let size = machine.disk.stat(path).ok()?.size;
    let mut cursor = if size < cursor.size {
        ResultCursor::default()
    } else {
        cursor
    };
    if size != cursor.offset {
        let file = machine.disk.open(path).ok()?;
        let start = cursor.offset;
        let read = for_each_complete_line(&*file, path, start, size, |line| {
            cursor.apply(line, &machine.zone);
        });
        cursor.offset = read.ok()?;
    }
    cursor.size = size;
    Some(cursor)
}

/// `codexTurnUsage(usage)`: what one response used, or `None` when `usage` is no record.
///
/// Codex counts what it read from the cache and what it wrote to it as input too. Here the three are apart, and
/// their sum is Codex's `input_tokens`.
#[must_use]
pub fn codex_turn_usage(usage: Option<&Value>) -> Option<TranscriptTurnUsage> {
    let usage = usage?.as_object()?;
    Some(turn_usage(|key| {
        usage.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }))
}

/// [`codex_turn_usage`] of a record that was only looked at.
pub(super) fn turn_usage_of(usage: &RecordView<'_>) -> TranscriptTurnUsage {
    turn_usage(|key| number_or_zero(usage, key))
}

fn turn_usage(number_or_zero: impl Fn(&str) -> f64) -> TranscriptTurnUsage {
    let tokens = |key| number_or_zero(key).max(0.0);
    let input = tokens("input_tokens");
    let cached = tokens("cached_input_tokens").min(input);
    let written = tokens("cache_write_input_tokens").min(input - cached);
    TranscriptTurnUsage {
        input_tokens: Number::new(input - cached - written),
        output_tokens: Number::new(tokens("output_tokens")),
        cache_creation_input_tokens: Number::new(written),
        cache_read_input_tokens: Number::new(cached),
    }
}

/// `isEmptyTurnUsage(usage)`
#[must_use]
pub fn is_empty_turn_usage(usage: &TranscriptTurnUsage) -> bool {
    let input =
        usage.input_tokens + usage.cache_creation_input_tokens + usage.cache_read_input_tokens;
    input + usage.output_tokens == Number::ZERO
}

fn number_or_zero(record: &RecordView<'_>, key: &str) -> f64 {
    record.number(key).unwrap_or(0.0)
}
