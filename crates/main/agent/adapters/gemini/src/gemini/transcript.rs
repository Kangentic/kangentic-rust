//! `transcript-parser.ts`: a chat file as the conversation the app shows.
//!
//! Older versions of Gemini wrote one JSON document. The newer ones add a line for each message, and lines that change,
//! remove or reorder the messages before them.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_agent_launch::conversation::{
    JsonlHistory, JsonlLine, JsonlWindowOptions, TranscriptPageRead, TranscriptPageReadRequest,
    jsonl_earlier_history, prepend_truncation_marker, read_jsonl_history_page, read_jsonl_window,
    split_jsonl_lines, stamp_origin,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, TranscriptBlock, TranscriptEntry, TranscriptPageUnavailableReason, TranscriptTurnUsage,
};
use serde_json::Value;

use super::home::gemini_chats_directory;
use super::session_history::{ChatFileName, find_chat_file};
use crate::json::{Record, as_javascript_holds_it, filled_text, list, object, parse_record, text};
use crate::text::filled;
use crate::{Machine, ParsedTranscriptWindow};

/// A message without an id is named by the number of its line, so lines are counted.
const UUIDS_NUMBER_LINES: bool = true;
/// How much of a file is read to tell the two kinds apart.
const GENERATION_PROBE_BYTES: u64 = 4096;

/// `parseGeminiTranscript(agentSessionId, filePath)`: the end of the conversation, `parse_window_bytes` of it.
#[must_use]
pub fn parse_gemini_transcript(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    parse_window_bytes: u64,
) -> Vec<TranscriptEntry> {
    let options = JsonlWindowOptions {
        start_byte: None,
        max_bytes: parse_window_bytes,
        count_omitted_lines: UUIDS_NUMBER_LINES,
    };
    let window = read_jsonl_window(&*machine.disk, path, options);
    if window.total_bytes == 0 {
        return Vec::new();
    }
    let trimmed = js::trim(&window.text);
    let is_whole_file = window.omitted_bytes == 0 && window.next_byte_offset >= window.total_bytes;
    if is_whole_file
        && trimmed.starts_with('{')
        && trimmed.ends_with('}')
        && !trimmed.contains('\n')
    {
        // The original takes one line for one document, so a chat whose only line is a message shows nothing.
        return tracing::trace_span!("transcript:parse-gemini").in_scope(|| {
            let mut conversation = Conversation::of(machine, agent_session_id);
            let mut document = parse_record(trimmed).unwrap_or_default();
            for (index, message) in taken_list(&mut document, "messages")
                .into_iter()
                .enumerate()
            {
                conversation.keep(message, 0, Some(index), None);
            }
            conversation.entries()
        });
    }
    let first_line = i64::try_from(window.omitted_line_count).ok();
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    let (entries, _) = parse_gemini_lines(machine, agent_session_id, &lines);
    if window.omitted_bytes == 0 {
        return entries;
    }
    let history = (!is_one_document(machine, path))
        .then(|| jsonl_earlier_history(agent_session_id, &window, UUIDS_NUMBER_LINES));
    prepend_truncation_marker(
        entries,
        window.omitted_bytes,
        window.total_bytes,
        history.as_ref(),
    )
}

/// `readGeminiTranscriptPage(agentSessionId, filePath, request)`
#[must_use]
pub fn read_gemini_transcript_page(
    machine: &Machine,
    agent_session_id: &str,
    path: Option<&str>,
    request: &TranscriptPageReadRequest,
) -> TranscriptPageRead {
    let Some(path) = filled(path) else {
        return TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing);
    };
    if is_one_document(machine, path) {
        return TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::UnsupportedAgent);
    }
    let history = JsonlHistory {
        disk: &*machine.disk,
        path,
        now_ms: &|| machine.clock.now_ms(),
        count_lines: UUIDS_NUMBER_LINES,
    };
    let mut parse_lines =
        |lines: &[JsonlLine<'_>]| parse_gemini_lines(machine, agent_session_id, lines).0;
    read_jsonl_history_page(&history, request, &mut parse_lines)
}

/// `parseGeminiTranscriptWindow(agentSessionId, filePath, startByte, maxBytes)`. The older kind of file comes whole
/// with the first part.
#[must_use]
pub fn parse_gemini_transcript_window(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    start_byte: u64,
    max_bytes: u64,
    parse_window_bytes: u64,
) -> ParsedTranscriptWindow {
    let source_path = Some(path.to_owned());
    if is_one_document(machine, path) {
        let total_bytes = machine.disk.stat(path).map_or(0, |stat| stat.size);
        let entries = if start_byte == 0 && total_bytes > 0 {
            parse_gemini_transcript(machine, agent_session_id, path, parse_window_bytes)
        } else {
            Vec::new()
        };
        return ParsedTranscriptWindow {
            entries,
            source_path,
            next_byte_offset: total_bytes,
            total_bytes,
            first_byte_offset: start_byte.min(total_bytes),
            end_byte: total_bytes,
        };
    }
    let read = |count_omitted_lines| {
        let options = JsonlWindowOptions {
            start_byte: Some(start_byte),
            max_bytes,
            count_omitted_lines,
        };
        read_jsonl_window(&*machine.disk, path, options)
    };
    let mut window = read(false);
    let first_line = (window.start_byte == 0).then_some(0);
    let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
    let (mut entries, is_named_by_line) = parse_gemini_lines(machine, agent_session_id, &lines);
    if is_named_by_line && window.start_byte > 0 {
        // Counting the lines before the window costs a read of all of them, so only a file that needs it pays.
        window = read(true);
        let first_line = i64::try_from(window.omitted_line_count).ok();
        let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
        (entries, _) = parse_gemini_lines(machine, agent_session_id, &lines);
    }
    ParsedTranscriptWindow {
        entries,
        source_path,
        next_byte_offset: window.next_byte_offset,
        total_bytes: window.total_bytes,
        first_byte_offset: window.start_byte,
        end_byte: window.end_byte,
    }
}

/// `isLegacyGeminiDocument(filePath)`: whether an older version wrote the file, as one document.
fn is_one_document(machine: &Machine, path: &str) -> bool {
    let probe = || {
        let file = machine.disk.open(path)?;
        let size = file.size()?;
        let length = usize::try_from(size.min(GENERATION_PROBE_BYTES)).unwrap_or(usize::MAX);
        std::io::Result::Ok((size, file.read_at(0, length)?))
    };
    let Ok((size, start)) = probe() else {
        return false;
    };
    let line_end = start.iter().position(|byte| *byte == b'\n');
    if line_end.is_none() && (start.len() as u64) < size {
        return true;
    }
    let first_line = &start[..line_end.unwrap_or(start.len())];
    parse_record(&String::from_utf8_lossy(first_line))
        .is_some_and(|record| list(&record, "messages").is_some())
}

/// The list a member holds, taken out of the record.
fn taken_list(record: &mut Record, key: &str) -> Vec<Value> {
    match record.get_mut(key) {
        Some(Value::Array(items)) => std::mem::take(items),
        _ => Vec::new(),
    }
}

/// `parseGeminiLines(agentSessionId, lines)`, and whether a message was named by the number of its line.
fn parse_gemini_lines(
    machine: &Machine,
    agent_session_id: &str,
    lines: &[JsonlLine<'_>],
) -> (Vec<TranscriptEntry>, bool) {
    tracing::trace_span!("transcript:parse-gemini").in_scope(|| {
        let mut conversation = Conversation::of(machine, agent_session_id);
        for line in lines {
            conversation.add_line(line);
        }
        (conversation.entries(), conversation.is_named_by_line)
    })
}

enum Kept {
    Message {
        message: Record,
        /// Where its line starts in the file. The older kind of file has no such place.
        position: Option<u64>,
    },
    /// The results of calls whose message is in an earlier part of the file.
    PatchedResults {
        message_uuid: String,
        calls: Vec<Record>,
        position: u64,
        ts: Option<i64>,
    },
}

struct Conversation<'a> {
    machine: &'a Machine,
    id: &'a str,
    kept: IndexMap<String, Kept>,
    latest_message_ts: Option<i64>,
    is_named_by_line: bool,
}

impl<'a> Conversation<'a> {
    fn of(machine: &'a Machine, id: &'a str) -> Self {
        Self {
            machine,
            id,
            kept: IndexMap::new(),
            latest_message_ts: None,
            is_named_by_line: false,
        }
    }

    fn add_line(&mut self, line: &JsonlLine<'_>) {
        let Some(mut record) = parse_record(line.text) else {
            return;
        };
        let line_number = line.line.unwrap_or(0);
        if let Some(Value::Object(set)) = record.get_mut("$set") {
            for (index, message) in taken_list(set, "messages").into_iter().enumerate() {
                self.keep(message, line_number, Some(index), Some(line.byte));
            }
        } else if let Some(id) = text(&record, "$rewindTo") {
            self.rewind_to(id);
        } else if let Some(patch) = object(&record, "$patch") {
            self.patch(patch, line.byte);
        } else {
            let ts = date_of(self.machine, &record);
            self.latest_message_ts = ts.or(self.latest_message_ts);
            self.keep(Value::Object(record), line_number, None, Some(line.byte));
        }
    }

    /// `keepMessage(...)`: a message that comes again takes the place of the first one.
    fn keep(
        &mut self,
        message: Value,
        line_number: i64,
        index_within_line: Option<usize>,
        position: Option<u64>,
    ) {
        let Value::Object(message) = message else {
            return;
        };
        if !matches!(text(&message, "type"), Some("user" | "gemini")) {
            return;
        }
        let id = filled_text(&message, "id").map(str::to_owned);
        self.is_named_by_line |= id.is_none();
        let id = id.unwrap_or_else(|| match index_within_line {
            None => format!("{}:{line_number}", self.id),
            Some(index) => format!("{}:{line_number}.{index}", self.id),
        });
        self.kept.insert(id, Kept::Message { message, position });
    }

    fn rewind_to(&mut self, message_id: &str) {
        let place = self.kept.get_index_of(message_id).unwrap_or(0);
        self.kept.truncate(place);
    }

    fn patch(&mut self, patch: &Record, position: u64) {
        // The patch itself is the first change, and what it lists comes after.
        self.patch_message(patch, position, 0);
        let updates = list(patch, "updates").into_iter().flatten();
        for (index, update) in updates.enumerate() {
            if let Some(update) = update.as_object() {
                self.patch_message(update, position, index + 1);
            }
        }
        let ids = |key| {
            list(patch, key)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        };
        let removed: HashSet<&str> = ids("removeIds").collect();
        if !removed.is_empty() {
            self.kept.retain(|id, _| !removed.contains(id.as_str()));
        }
        // Each one goes to the end in turn, so the last place an id has in the list counts.
        let places: HashMap<&str, usize> = ids("orderIds").zip(0..).collect();
        if !places.is_empty() {
            self.kept
                .sort_by_cached_key(|id, _| places.get(id.as_str()).copied());
        }
    }

    /// `applySinglePatch(...)`
    fn patch_message(&mut self, patch: &Record, position: u64, index: usize) {
        let Some(message_id) = filled_text(patch, "id") else {
            return;
        };
        let calls = list(patch, "toolCalls").into_iter().flatten();
        let with_results = calls
            .filter_map(Value::as_object)
            .filter(|call| call.contains_key("result"));
        if let Some(Kept::Message { message, .. }) = self.kept.get_mut(message_id) {
            if let Some(content) = patch.get("content") {
                message.insert("content".to_owned(), content.clone());
            }
            let Some(Value::Array(calls)) = message.get_mut("toolCalls") else {
                return;
            };
            for patched in with_results {
                let mut calls = calls.iter_mut().filter_map(Value::as_object_mut);
                let call = calls.find(|call| is_same_id(call.get("id"), patched.get("id")));
                if let Some((call, result)) = call.zip(patched.get("result")) {
                    call.insert("result".to_owned(), result.clone());
                }
            }
            return;
        }
        let named = with_results.filter(|call| text(call, "id").is_some());
        let calls: Vec<Record> = named.cloned().collect();
        if !calls.is_empty() {
            let kept = Kept::PatchedResults {
                message_uuid: message_id.to_owned(),
                calls,
                position,
                ts: self.latest_message_ts,
            };
            self.kept.insert(format!("$patch:{position}.{index}"), kept);
        }
    }

    /// `entriesFromMessages(agentSessionId, kept)`
    fn entries(&self) -> Vec<TranscriptEntry> {
        let mut entries = Vec::new();
        for (key, kept) in &self.kept {
            let first_new = entries.len();
            let position = match kept {
                Kept::Message { message, position } => {
                    add_message_entries(self.machine, key, message, &mut entries);
                    *position
                }
                Kept::PatchedResults {
                    message_uuid,
                    calls,
                    position,
                    ts,
                } => {
                    let ts = Number::new(ts.unwrap_or_else(|| self.machine.clock.now_ms()) as f64);
                    let results = calls
                        .iter()
                        .map(|call| tool_result(message_uuid, ts, call, None));
                    entries.extend(results);
                    Some(*position)
                }
            };
            if let Some(position) = position {
                stamp_origin(&mut entries[first_new..], self.id, position);
            }
        }
        entries
    }
}

/// `left === right`, for two ids. Two missing ones are the same.
fn is_same_id(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(Value::Number(left)), Some(Value::Number(right))) => left.as_f64() == right.as_f64(),
        (Some(Value::Array(_) | Value::Object(_)), _) => false,
        (left, right) => left == right,
    }
}

/// The time a record names.
fn date_of(machine: &Machine, record: &Record) -> Option<i64> {
    js::parse_date(text(record, "timestamp")?, &machine.time_zone)
}

fn has_tool_result(call: &Record) -> bool {
    let is_given = |key| call.get(key).is_some_and(|value| !value.is_null());
    is_given("result")
        || is_given("resultDisplay")
        || matches!(
            text(call, "status"),
            Some("success" | "error" | "cancelled")
        )
}

fn count(tokens: &Record, key: &str) -> f64 {
    let count = tokens.get(key).and_then(Value::as_f64);
    count.filter(|count| *count > 0.0).unwrap_or(0.0)
}

/// `turnUsageFromTokens(tokens)`. Gemini counts what it read from its cache as input too, and its thoughts apart.
#[must_use]
pub fn turn_usage_from_tokens(tokens: Option<&Value>) -> Option<TranscriptTurnUsage> {
    let tokens = tokens?.as_object()?;
    let input = count(tokens, "input");
    let cached = count(tokens, "cached").min(input);
    Some(TranscriptTurnUsage {
        input_tokens: Number::new(input - cached),
        output_tokens: Number::new(count(tokens, "output") + count(tokens, "thoughts")),
        cache_creation_input_tokens: Number::ZERO,
        cache_read_input_tokens: Number::new(cached),
    })
}

fn tool_result(uuid: &str, ts: Number, call: &Record, is_error: Option<bool>) -> TranscriptEntry {
    TranscriptEntry::ToolResult {
        uuid: uuid.to_owned(),
        ts,
        ts_precision: None,
        tool_use_id: text(call, "id").unwrap_or_default().to_owned(),
        content: tool_call_output(call),
        is_error,
        approval: None,
        plan: None,
        answers: None,
        origin: None,
    }
}

fn thinking_blocks(message: &Record) -> impl Iterator<Item = TranscriptBlock> {
    let thoughts = list(message, "thoughts").into_iter().flatten();
    thoughts.filter_map(Value::as_object).filter_map(|thought| {
        let part = |key| js::trim(text(thought, key).unwrap_or_default());
        let text = match (part("subject"), part("description")) {
            ("", "") => return None,
            ("", text) | (text, "") => text.to_owned(),
            (subject, description) => format!("{subject}: {description}"),
        };
        Some(TranscriptBlock::Thinking { text })
    })
}

/// `appendMessageEntries(uuid, message, entries)`
fn add_message_entries(
    machine: &Machine,
    uuid: &str,
    message: &Record,
    entries: &mut Vec<TranscriptEntry>,
) {
    let ts = date_of(machine, message);
    let ts = Number::new(ts.unwrap_or_else(|| machine.clock.now_ms()) as f64);
    let content = message.get("content");
    if text(message, "type") == Some("user") {
        let text = content_text(content);
        if !text.is_empty() && !text.starts_with("<session_context>") {
            entries.push(TranscriptEntry::User {
                uuid: uuid.to_owned(),
                ts,
                ts_precision: None,
                text,
                origin: None,
                interrupt: None,
            });
        }
        return;
    }
    let mut blocks: Vec<TranscriptBlock> = thinking_blocks(message).collect();
    let said = match content {
        Some(Value::String(said)) => said.clone(),
        content => content_text(content),
    };
    if !js::trim(&said).is_empty() {
        blocks.push(TranscriptBlock::Text { text: said });
    }
    let mut results = Vec::new();
    let calls = list(message, "toolCalls").into_iter().flatten();
    for call in calls.filter_map(Value::as_object) {
        blocks.push(TranscriptBlock::ToolUse {
            id: text(call, "id").unwrap_or_default().to_owned(),
            name: text(call, "name").unwrap_or("tool").to_owned(),
            input: call.get("args").map_or(Value::Null, as_javascript_holds_it),
            asks_user: None,
        });
        if has_tool_result(call) {
            let is_error = text(call, "status") == Some("error");
            results.push(tool_result(uuid, ts, call, Some(is_error)));
        }
    }
    if !blocks.is_empty() {
        entries.push(TranscriptEntry::Assistant {
            uuid: uuid.to_owned(),
            ts,
            ts_precision: None,
            model: text(message, "model").map(str::to_owned),
            agent_name: None,
            usage: turn_usage_from_tokens(message.get("tokens")),
            blocks,
            origin: None,
        });
    }
    entries.append(&mut results);
}

/// `joinContentText(content)`
fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => js::trim(text).to_owned(),
        Some(Value::Array(blocks)) => {
            let texts = blocks
                .iter()
                .filter_map(|block| text(block.as_object()?, "text"));
            js::trim(&texts.collect::<String>()).to_owned()
        }
        _ => String::new(),
    }
}

/// `extractToolCallOutput(call)`
fn tool_call_output(call: &Record) -> String {
    let shown = |value: &Value| match value {
        Value::String(text) => text.clone(),
        value => js::stringify_pretty(value),
    };
    let parts = list(call, "result")
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let response = object(object(part.as_object()?, "functionResponse")?, "response")?;
            response.get("output").map(shown)
        });
    let parts: Vec<String> = parts.collect();
    if parts.is_empty() {
        call.get("resultDisplay").map(shown).unwrap_or_default()
    } else {
        parts.join("\n")
    }
}

/// `locateGeminiTranscriptFile(agentSessionId, cwd, place)`: looks once, where `GeminiSessions::locate` waits.
#[must_use]
pub fn locate_gemini_transcript_file(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    let folder = gemini_chats_directory(machine, cwd, place);
    find_chat_file(machine, &folder, &ChatFileName::of(agent_session_id))
}

/// `reportedGeminiChatFile(agentSessionId, reportedPath, place)`: the path a hook reported, when it has the name of
/// this session's file.
#[must_use]
pub fn reported_gemini_chat_file(
    machine: &Machine,
    agent_session_id: &str,
    reported_path: Option<&str>,
    place: Option<&CliPlace>,
) -> Option<String> {
    let platform = machine.platform;
    let path = host_path_for_target(filled(reported_path)?, place, platform);
    let is_chat_file = platform.is_absolute(&path)
        && ChatFileName::of(agent_session_id).is_match(platform.basename(&path));
    is_chat_file.then_some(path)
}

/// `resolveGeminiTranscriptFile(agentSessionId, cwd, place, reportedPath)`
#[must_use]
pub fn resolve_gemini_transcript_file(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> Option<String> {
    reported_gemini_chat_file(machine, agent_session_id, reported_path, place)
        .filter(|path| machine.disk.exists(path))
        .or_else(|| locate_gemini_transcript_file(machine, agent_session_id, cwd, place))
}
