//! `transcript-usage.ts`: the tokens and the tools of a chat. A file that grew is read from where the last read ended.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::conversation::{CallWindow, for_each_complete_line};
use kangentic_agent_launch::disk::OpenFile;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, PerToolStat, TranscriptToolCounts, TranscriptUsage};
use serde_json::Value;

use super::answer_stream::as_gemini_message;
use super::transcript::turn_usage_from_tokens;
use crate::json::{Record, filled_text, list, object, parse_record, text};
use crate::{Machine, lock};

const CURSOR_LIMIT: usize = 16;
const BYTES_PER_ENTRY: u64 = 128;
const CURSOR_BYTE_BUDGET: u64 = 32 * 1024 * 1024;
const TAIL_BYTES: u64 = 64;
const CHARACTERS_PER_TOKEN: usize = 4;

struct Call {
    /// Infinite for a call without a time.
    time_ms: f64,
    tool_name: String,
    result_tokens: Option<f64>,
}

#[derive(Clone, Copy, Default)]
struct Tokens {
    input: f64,
    output: f64,
}

/// What a chat file held up to `offset`.
#[derive(Default)]
struct Cursor {
    inode: u64,
    modified_ns: i128,
    offset: u64,
    /// The last bytes before `offset`. Other bytes there mean that the file was written anew.
    tail: Vec<u8>,
    calls: Vec<Call>,
    call_by_id: HashMap<String, usize>,
    tokens_by_message: IndexMap<String, Tokens>,
    /// Of messages without an id, which cannot be told apart when they come again.
    anonymous_tokens: Tokens,
}

/// A cursor, and how much memory it is taken to need.
#[derive(Default)]
struct Held {
    cursor: Arc<Mutex<Cursor>>,
    bytes: u64,
}

/// The cursors of the chats that were read last. The app has one of these.
#[derive(Default)]
pub struct GeminiUsageCursors {
    by_path: Mutex<IndexMap<String, Held>>,
}

impl GeminiUsageCursors {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `geminiTranscriptUsage(filePath)`
    #[must_use]
    pub fn usage(&self, machine: &Machine, path: &str) -> Option<TranscriptUsage> {
        self.read(machine, path, |cursor| {
            let mut total = cursor.anonymous_tokens;
            for tokens in cursor.tokens_by_message.values() {
                total.input += tokens.input;
                total.output += tokens.output;
            }
            let is_empty =
                cursor.tokens_by_message.is_empty() && total.input == 0.0 && total.output == 0.0;
            (!is_empty).then(|| TranscriptUsage {
                input_tokens: Number::new(total.input),
                output_tokens: Number::new(total.output),
            })
        })?
    }

    /// `geminiTranscriptToolCounts(filePath, sinceMs, untilMs)`: the tools in the order they were first called.
    #[must_use]
    pub fn tool_counts(
        &self,
        machine: &Machine,
        path: &str,
        window: CallWindow,
    ) -> Option<TranscriptToolCounts> {
        self.read(machine, path, |cursor| {
            let mut tools: IndexMap<&str, (f64, Option<f64>)> = IndexMap::new();
            for call in cursor.calls_in(window) {
                let (count, tokens) = tools.entry(&call.tool_name).or_default();
                *count += 1.0;
                if let Some(result) = call.result_tokens {
                    *tokens = Some(tokens.unwrap_or(0.0) + result);
                }
            }
            let stat = |(tool_name, (count, tokens)): (&&str, &(f64, Option<f64>))| PerToolStat {
                tool_name: (*tool_name).to_owned(),
                call_count: Number::new(*count),
                total_duration_ms: Number::ZERO,
                interrupted_count: Number::ZERO,
                waited_count: None,
                cost_usd: None,
                input_tokens: None,
                output_tokens: None,
                result_tokens: tokens.map(Number::new),
            };
            (!tools.is_empty()).then(|| TranscriptToolCounts {
                tool_call_count: Number::new(tools.values().map(|(count, _)| count).sum()),
                tool_breakdown: tools.iter().map(stat).collect(),
            })
        })?
    }

    /// `geminiTranscriptToolResultTokens(filePath, sinceMs, untilMs)`
    #[must_use]
    pub fn tool_result_tokens(
        &self,
        machine: &Machine,
        path: &str,
        window: CallWindow,
    ) -> Option<IndexMap<String, Number>> {
        self.read(machine, path, |cursor| {
            let mut by_tool: IndexMap<String, Number> = IndexMap::new();
            for call in cursor.calls_in(window) {
                if let Some(tokens) = call.result_tokens {
                    *by_tool
                        .entry(call.tool_name.clone())
                        .or_insert(Number::ZERO) += Number::new(tokens);
                }
            }
            by_tool
        })
    }

    /// Reads what was added to the file, and shows the whole. Two reads of one file come after one another.
    fn read<Seen>(
        &self,
        machine: &Machine,
        path: &str,
        view: impl FnOnce(&Cursor) -> Seen,
    ) -> Option<Seen> {
        let shared = {
            let mut by_path = lock(&self.by_path);
            let held = by_path.entry(path.to_owned()).or_default();
            Arc::clone(&held.cursor)
        };
        let mut cursor = lock(&shared);
        if cursor.advance(machine, path).is_err() {
            // What was read may be half of a change, so the next read starts anew.
            *cursor = Cursor::default();
            lock(&self.by_path).shift_remove(path);
            return None;
        }
        let entries = cursor.calls.len() + cursor.tokens_by_message.len();
        let held = Held {
            cursor: Arc::clone(&shared),
            bytes: entries as u64 * BYTES_PER_ENTRY,
        };
        let options = BoundedLruOptions {
            limit: CURSOR_LIMIT,
            byte_budget: CURSOR_BYTE_BUDGET,
            size_of: |held: &Held| held.bytes,
            min_retained: 1,
        };
        touch_bounded(&mut lock(&self.by_path), path.to_owned(), held, &options);
        Some(view(&cursor))
    }
}

/// The bytes before `offset`, at most [`TAIL_BYTES`] of them.
fn read_tail(file: &dyn OpenFile, offset: u64) -> io::Result<Vec<u8>> {
    let length = TAIL_BYTES.min(offset);
    if length == 0 {
        return Ok(Vec::new());
    }
    file.read_at(
        offset - length,
        usize::try_from(length).unwrap_or(usize::MAX),
    )
}

impl Cursor {
    fn advance(&mut self, machine: &Machine, path: &str) -> io::Result<()> {
        let (disk, zone) = (&*machine.disk, &machine.time_zone);
        // A plain `stat` has no file number on Windows.
        let stat = disk.identity(path)?;
        let is_same_file = stat.inode == self.inode;
        if is_same_file && stat.size == self.offset && stat.modified_ns == self.modified_ns {
            return Ok(());
        }
        if path.ends_with(".json") {
            let document = disk.read_text(path)?;
            *self = Self::default();
            if let Some(document) = parse_record(js::trim(&document)) {
                self.apply_record(&document, zone);
            }
            self.offset = stat.size;
        } else {
            let file = disk.open(path)?;
            let has_only_grown = is_same_file
                && stat.size >= self.offset
                && stat.modified_ns >= self.modified_ns
                && read_tail(&*file, self.offset)? == self.tail;
            if !has_only_grown {
                *self = Self::default();
            }
            let start = self.offset;
            self.offset = for_each_complete_line(&*file, path, start, stat.size, |line| {
                self.apply_line(line, zone)
            })?;
            self.tail = read_tail(&*file, self.offset)?;
        }
        self.inode = stat.inode;
        self.modified_ns = stat.modified_ns;
        Ok(())
    }

    fn calls_in(&self, window: CallWindow) -> impl Iterator<Item = &Call> {
        let bound = |given: Option<f64>| given.filter(|bound| bound.is_finite());
        let (since_ms, until_ms) = (bound(window.since_ms), bound(window.until_ms));
        let since_ms = since_ms.unwrap_or(f64::NEG_INFINITY);
        // A call without a time counts only where nothing ends the window.
        let is_before_end = move |call: &Call| until_ms.is_none_or(|until| call.time_ms < until);
        self.calls
            .iter()
            .filter(move |call| call.time_ms >= since_ms && is_before_end(call))
    }

    fn apply_line(&mut self, line: &str, zone: &TimeZone) {
        let may_count = ["\"tokens\"", "\"toolCalls\"", "\"messages\""];
        if may_count.iter().any(|key| line.contains(key))
            && let Some(record) = parse_record(js::trim(line))
        {
            self.apply_record(&record, zone);
        }
    }

    fn apply_record(&mut self, record: &Record, zone: &TimeZone) {
        if let Some(patch) = object(record, "$patch") {
            self.apply_patch(patch);
            return;
        }
        match list(object(record, "$set").unwrap_or(record), "messages") {
            Some(messages) => {
                for message in messages.iter().filter_map(as_gemini_message) {
                    self.apply_message(message, zone);
                }
            }
            None if text(record, "type") == Some("gemini") => self.apply_message(record, zone),
            None => {}
        }
    }

    fn apply_message(&mut self, message: &Record, zone: &TimeZone) {
        if let Some(usage) = turn_usage_from_tokens(message.get("tokens")) {
            let tokens = Tokens {
                input: usage.input_tokens.get() + usage.cache_read_input_tokens.get(),
                output: usage.output_tokens.get(),
            };
            if let Some(id) = filled_text(message, "id") {
                self.tokens_by_message.insert(id.to_owned(), tokens);
            } else {
                self.anonymous_tokens.input += tokens.input;
                self.anonymous_tokens.output += tokens.output;
            }
        }
        let time_of = |record: &Record| js::parse_date(text(record, "timestamp")?, zone);
        let calls = list(message, "toolCalls").into_iter().flatten();
        for call in calls.filter_map(Value::as_object) {
            let id = filled_text(call, "id");
            let result_tokens = call.get("result").and_then(estimate_result_tokens);
            if let Some(known) = id.and_then(|id| self.call_by_id.get(id)) {
                let known = &mut self.calls[*known];
                known.result_tokens = result_tokens.or(known.result_tokens);
                continue;
            }
            if let Some(id) = id {
                self.call_by_id.insert(id.to_owned(), self.calls.len());
            }
            let time_ms = time_of(call).or_else(|| time_of(message));
            self.calls.push(Call {
                time_ms: time_ms.map_or(f64::INFINITY, |time| time as f64),
                tool_name: filled_text(call, "name").unwrap_or("tool").to_owned(),
                result_tokens,
            });
        }
    }

    /// Gives calls that are known the results a later line holds.
    fn apply_patch(&mut self, patch: &Record) {
        let updates = list(patch, "updates").into_iter().flatten();
        let patches = std::iter::once(patch).chain(updates.filter_map(Value::as_object));
        let calls = patches
            .filter_map(|patch| list(patch, "toolCalls"))
            .flatten();
        for call in calls.filter_map(Value::as_object) {
            let known = text(call, "id").and_then(|id| self.call_by_id.get(id));
            let tokens = call.get("result").and_then(estimate_result_tokens);
            if let Some((known, tokens)) = known.zip(tokens) {
                self.calls[*known].result_tokens = Some(tokens);
            }
        }
    }
}

/// `estimateResultTokens(result)`: a quarter of the characters the agent was given. `None` for no result.
#[must_use]
pub fn estimate_result_tokens(result: &Value) -> Option<f64> {
    if result.is_null() {
        return None;
    }
    let characters_of = |part: &Value| match part {
        Value::String(text) => js::length(text),
        Value::Object(part) => {
            let said = text(part, "text").map_or(0, js::length);
            let response =
                object(part, "functionResponse").and_then(|answer| answer.get("response"));
            let output = response.map_or(0, |response| {
                let output = response
                    .as_object()
                    .and_then(|response| text(response, "output"));
                output.map_or_else(|| js::length(&js::stringify(response)), js::length)
            });
            said + output
        }
        _ => 0,
    };
    let characters: usize = match result {
        Value::Array(parts) => parts.iter().map(characters_of).sum(),
        part => characters_of(part),
    };
    Some(characters.div_ceil(CHARACTERS_PER_TOKEN) as f64)
}
