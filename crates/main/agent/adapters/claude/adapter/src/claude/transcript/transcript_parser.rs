//! `transcript-parser.ts`: the conversation file Claude writes, one JSON record on each line.
//!
//! The original measures how long a parse holds its one thread (`timeSyncWork`). Here a parse runs on a thread for
//! blocking work, so it holds nothing.

mod entries;
mod tool_calls;

use std::fmt;
use std::io;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir, cli_path_for_target};
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::conversation::{
    CallWindow, JsonlHistory, JsonlWindowOptions, MAX_PARSE_SOURCE_BYTES, ToolCallCursors,
    TranscriptPageRead, TranscriptPageReadRequest, jsonl_earlier_history,
    prepend_truncation_marker, read_jsonl_history_page, read_jsonl_window, split_jsonl_lines,
    stream_jsonl_views,
};
use kangentic_shared_types::{Number, TranscriptEntry, TranscriptToolCounts, TranscriptUsage};

use crate::Machine;
use crate::turns::{Turns, locked};

use super::thinking_signature::UnrecognizedThinkingReport;
use entries::EntryReader;
use tool_calls::{IsSidechain, apply_tool_call_line};

/// Claude's records name themselves, so a page does not count lines to name one.
const UUIDS_NUMBER_LINES: bool = false;
const CLAUDE_SLUG_MAX_LENGTH: usize = 200;

/// The hash Claude puts behind a long folder name, over JavaScript's 32-bit numbers.
fn claude_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        (hash << 5).wrapping_sub(hash).wrapping_add(i32::from(unit))
    })
}

/// `value.toString(36)`
fn base_36(mut value: u32) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit(value % 36, 36).unwrap_or('0'));
        value /= 36;
        if value == 0 {
            return digits.iter().rev().collect();
        }
    }
}

/// The name of the folder Claude keeps the conversations of a working folder in.
#[must_use]
pub fn claude_project_slug(cwd: &str) -> String {
    let mut slug: String = cwd
        .encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect();
    if slug.len() > CLAUDE_SLUG_MAX_LENGTH {
        slug.truncate(CLAUDE_SLUG_MAX_LENGTH);
        slug.push('-');
        slug.push_str(&base_36(claude_string_hash(cwd).unsigned_abs()));
    }
    slug
}

/// Where Claude writes a conversation that runs in `cwd`. `home` is this computer's, for an agent that runs here.
#[must_use]
pub fn locate_claude_transcript_file(
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    home: &str,
    platform: Platform,
) -> String {
    let slug = match place {
        Some(place) => claude_project_slug(&cli_path_for_target(cwd, Some(place), platform)),
        None => claude_project_slug(cwd),
    };
    platform.join(&[
        cli_home_dir(place, home),
        ".claude",
        "projects",
        &slug,
        &format!("{agent_session_id}.jsonl"),
    ])
}

/// A conversation that was parsed, and where the next parse goes on.
#[derive(Debug)]
struct ParsedConversation {
    modified_ns: i128,
    size: u64,
    window_start_byte: u64,
    /// The start of a line whose end is not written yet.
    carry: Vec<u8>,
    entries: Arc<Vec<TranscriptEntry>>,
    usage_attributed_message_ids: IndexSet<String>,
}

const PARSED_LIMIT: usize = 32;
const PARSED_BYTE_BUDGET: u64 = 64 * 1024 * 1024;
/// How many windows a conversation may grow to before only its last one is read again.
const MAX_RETAINED_WINDOWS: u64 = 2;
/// How many message ids go on from one window to the next.
const SEAM_CARRY_LIMIT: usize = 16;

/// How much of the conversations is read and kept. The app uses the default.
#[derive(Debug, Clone, Copy)]
pub struct ParseLimits {
    pub window_bytes: u64,
    pub retained_bytes: u64,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            window_bytes: MAX_PARSE_SOURCE_BYTES,
            retained_bytes: PARSED_BYTE_BUDGET,
        }
    }
}

/// The entries of one part of a conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct ClaudeTranscriptWindow {
    pub entries: Vec<TranscriptEntry>,
    pub next_byte_offset: u64,
    pub total_bytes: u64,
    pub first_byte_offset: u64,
    pub end_byte: u64,
}

/// Reads Claude's conversations, and keeps the ones it read last. The app has one.
pub struct ClaudeTranscripts {
    machine: Machine,
    limits: ParseLimits,
    parsed: Mutex<IndexMap<String, ParsedConversation>>,
    turns: Turns,
    tool_calls: ToolCallCursors<IsSidechain>,
    thinking_report: UnrecognizedThinkingReport,
}

impl fmt::Debug for ClaudeTranscripts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeTranscripts")
            .finish_non_exhaustive()
    }
}

impl ClaudeTranscripts {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self::with_limits(machine, ParseLimits::default())
    }

    #[must_use]
    pub fn with_limits(machine: Machine, limits: ParseLimits) -> Self {
        Self {
            machine,
            limits,
            parsed: Mutex::default(),
            turns: Turns::default(),
            tool_calls: ToolCallCursors::new(apply_tool_call_line),
            thinking_report: UnrecognizedThinkingReport::default(),
        }
    }

    fn conversation_id_of<'path>(&self, path: &'path str) -> &'path str {
        self.machine.platform.basename_without(path, ".jsonl")
    }

    fn entry_reader<'reader>(
        &'reader self,
        conversation_id: &'reader str,
        usage_attributed_message_ids: &'reader mut IndexSet<String>,
    ) -> EntryReader<'reader> {
        EntryReader {
            machine: &self.machine,
            thinking_report: &self.thinking_report,
            conversation_id,
            usage_attributed_message_ids,
        }
    }

    /// One page of a conversation, older or newer than a place in it.
    pub fn read_page(&self, path: &str, request: &TranscriptPageReadRequest) -> TranscriptPageRead {
        let history = JsonlHistory {
            disk: &*self.machine.disk,
            path,
            now_ms: &|| self.machine.clock.now_ms(),
            count_lines: UUIDS_NUMBER_LINES,
        };
        read_jsonl_history_page(&history, request, &mut |lines| {
            let mut entries = Vec::new();
            self.entry_reader(self.conversation_id_of(path), &mut IndexSet::new())
                .read(lines, &mut entries);
            entries
        })
    }

    /// `parseClaudeTranscript(filePath)`: the whole conversation, or its end when it is long. Only what was
    /// written since the last call is read, and a file that is gone has no entries.
    ///
    /// A bug kept from the original: the first read parses a last line that has no line end yet, and the next one
    /// goes on behind it. When that line was cut, its end is read alone and the record is lost.
    pub fn parse(&self, path: &str) -> Arc<Vec<TranscriptEntry>> {
        self.turns.take(path, || {
            let previous = locked(&self.parsed).shift_remove(path);
            let Ok(stat) = self.machine.disk.stat(path) else {
                return Arc::default();
            };
            let grown = previous
                .filter(|previous| {
                    stat.size > previous.size
                        && stat.modified_ns >= previous.modified_ns
                        && stat.size - previous.window_start_byte
                            <= MAX_RETAINED_WINDOWS * self.limits.window_bytes
                })
                .and_then(|previous| {
                    self.read_on(path, previous, stat.size, stat.modified_ns)
                        .ok()
                });
            let Some(parsed) = grown.or_else(|| self.parse_tail(path, stat.size, stat.modified_ns))
            else {
                return Arc::default();
            };
            let entries = Arc::clone(&parsed.entries);
            self.retain(path, parsed);
            entries
        })
    }

    /// Adds the lines the agent wrote since the last read.
    fn read_on(
        &self,
        path: &str,
        mut parsed: ParsedConversation,
        size: u64,
        modified_ns: i128,
    ) -> io::Result<ParsedConversation> {
        let appended = self.read_byte_range(path, parsed.size, size)?;
        let start_byte = parsed.size - parsed.carry.len() as u64;
        let mut bytes = std::mem::take(&mut parsed.carry);
        bytes.extend_from_slice(&appended);
        let whole_lines = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |end| end + 1);
        parsed.carry = bytes.split_off(whole_lines);
        if !bytes.is_empty() {
            let text = String::from_utf8_lossy(&bytes);
            self.entry_reader(
                self.conversation_id_of(path),
                &mut parsed.usage_attributed_message_ids,
            )
            .read(
                &split_jsonl_lines(&text, start_byte, None),
                Arc::make_mut(&mut parsed.entries),
            );
        }
        parsed.size = size;
        parsed.modified_ns = modified_ns;
        Ok(parsed)
    }

    fn read_byte_range(&self, path: &str, start: u64, end: u64) -> io::Result<Vec<u8>> {
        let length = usize::try_from(end - start).unwrap_or(usize::MAX);
        let bytes = self.machine.disk.open(path)?.read_at(start, length)?;
        if bytes.len() < length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(bytes)
    }

    /// Reads the last window of the file. `None` for an empty one.
    fn parse_tail(&self, path: &str, size: u64, modified_ns: i128) -> Option<ParsedConversation> {
        let options = JsonlWindowOptions {
            start_byte: None,
            max_bytes: self.limits.window_bytes,
            count_omitted_lines: UUIDS_NUMBER_LINES,
        };
        let window = read_jsonl_window(&*self.machine.disk, path, options);
        if window.total_bytes == 0 {
            return None;
        }
        let conversation_id = self.conversation_id_of(path);
        let mut entries = Vec::new();
        let mut usage_attributed_message_ids = IndexSet::new();
        self.entry_reader(conversation_id, &mut usage_attributed_message_ids)
            .read(
                &split_jsonl_lines(&window.text, window.start_byte, None),
                &mut entries,
            );
        let history = jsonl_earlier_history(conversation_id, &window, UUIDS_NUMBER_LINES);
        let entries = prepend_truncation_marker(
            entries,
            window.omitted_bytes,
            window.total_bytes,
            Some(&history),
        );
        Some(ParsedConversation {
            modified_ns,
            size,
            window_start_byte: window.start_byte,
            carry: Vec::new(),
            entries: Arc::new(entries),
            usage_attributed_message_ids,
        })
    }

    /// Keeps the conversation as the newest one.
    fn retain(&self, path: &str, parsed: ParsedConversation) {
        let options = BoundedLruOptions {
            limit: PARSED_LIMIT,
            byte_budget: self.limits.retained_bytes,
            size_of: |held: &ParsedConversation| held.size.saturating_sub(held.window_start_byte),
            min_retained: 1,
        };
        touch_bounded(&mut locked(&self.parsed), path.to_owned(), parsed, &options);
    }

    /// `parseClaudeTranscriptWindow(...)`: one part of the conversation, of which nothing is kept.
    ///
    /// Claude repeats a message's usage on each of its lines, and it counts once. A caller that walks a file from
    /// window to window hands the same `attributed_message_ids` to each.
    pub fn parse_window(
        &self,
        path: &str,
        start_byte: u64,
        max_bytes: u64,
        attributed_message_ids: &mut IndexSet<String>,
    ) -> ClaudeTranscriptWindow {
        let options = JsonlWindowOptions {
            start_byte: Some(start_byte),
            max_bytes,
            count_omitted_lines: false,
        };
        let window = read_jsonl_window(&*self.machine.disk, path, options);
        let mut entries = Vec::new();
        self.entry_reader(self.conversation_id_of(path), attributed_message_ids)
            .read(
                &split_jsonl_lines(&window.text, window.start_byte, None),
                &mut entries,
            );
        let too_many = attributed_message_ids
            .len()
            .saturating_sub(SEAM_CARRY_LIMIT);
        attributed_message_ids.drain(..too_many);
        ClaudeTranscriptWindow {
            entries,
            next_byte_offset: window.next_byte_offset,
            total_bytes: window.total_bytes,
            first_byte_offset: window.start_byte,
            end_byte: window.end_byte,
        }
    }

    /// `parseClaudeTranscriptUsage(filePath)`: the tokens of the whole conversation, or `None` when the file could
    /// not be read to its end or names none.
    pub fn parse_usage(&self, path: &str) -> Option<TranscriptUsage> {
        let mut usage_by_message_id: IndexMap<String, TranscriptUsage> = IndexMap::new();
        let read_whole_file = stream_jsonl_views(&*self.machine.disk, path, |record, _| {
            if record.text("type") == Some("assistant")
                && let Some(message) = record.object("message")
                && let Some(message_id) = message.filled_text("id")
                && let Some(usage) = message.object("usage")
            {
                let tokens = |key| Number::new(usage.number(key).unwrap_or(0.0));
                let used = TranscriptUsage {
                    input_tokens: tokens("input_tokens")
                        + tokens("cache_creation_input_tokens")
                        + tokens("cache_read_input_tokens"),
                    output_tokens: tokens("output_tokens"),
                };
                usage_by_message_id.insert(message_id.to_owned(), used);
            }
            ControlFlow::Continue(())
        });
        if !read_whole_file || usage_by_message_id.is_empty() {
            return None;
        }
        let sum =
            |tokens: fn(&TranscriptUsage) -> Number| usage_by_message_id.values().map(tokens).sum();
        Some(TranscriptUsage {
            input_tokens: sum(|usage| usage.input_tokens),
            output_tokens: sum(|usage| usage.output_tokens),
        })
    }

    /// `parseClaudeTranscriptToolCounts(...)`: how often each tool was called in a span of time.
    pub fn parse_tool_counts(
        &self,
        path: &str,
        window: CallWindow,
    ) -> Option<TranscriptToolCounts> {
        self.tool_calls.read(&*self.machine.disk, path, |cursor| {
            cursor.tool_counts_in(window)
        })
    }

    /// `parseClaudeTranscriptToolResultTokens(...)`: about how many tokens the results of each tool cost.
    pub fn parse_tool_result_tokens(
        &self,
        path: &str,
        window: CallWindow,
    ) -> Option<IndexMap<String, Number>> {
        self.tool_calls.read(&*self.machine.disk, path, |cursor| {
            Some(cursor.result_tokens_in(window))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_number_in_base_36() {
        assert_eq!(base_36(0), "0");
        assert_eq!(base_36(35), "z");
        assert_eq!(base_36(i32::MIN.unsigned_abs()), "zik0zk");
    }
}
