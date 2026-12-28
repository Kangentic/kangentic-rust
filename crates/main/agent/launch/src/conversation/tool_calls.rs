//! The tool calls of a conversation file, read on from where the last read stopped.
//!
//! The list of a session's tool calls asks again at every call, so a read costs only what the agent wrote since.
//! An agent writes every run of a conversation to one file, so a question names a span of time.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_shared_domain::js::parse_date;
use kangentic_shared_types::{Number, PerToolStat, TranscriptToolCounts};
use serde_json::Value;

use crate::bounded::{BoundedLruOptions, touch_bounded};
use crate::disk::{Disk, OpenFile, text_of};
use crate::js;

/// How much is read at once.
pub const TOOL_CALL_READ_CHUNK_BYTES: u64 = 4 * 1024 * 1024;

const CURSOR_LIMIT: usize = 16;
const BYTES_PER_CALL: u64 = 128;
const CURSOR_BYTE_BUDGET: u64 = 32 * 1024 * 1024;
const TAIL_BYTES: u64 = 64;

/// One tool call. `Extra` is what an agent's own reader keeps beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallEntry<Extra = ()> {
    /// When the line was written, or infinity when it does not say.
    pub timestamp_ms: f64,
    pub tool_name: String,
    /// `None` until its result is there.
    pub result_tokens: Option<Number>,
    pub extra: Extra,
}

/// The calls read so far, and where the next read starts.
#[derive(Debug)]
pub struct ToolCallCursor<Extra = ()> {
    inode: u64,
    modified_ns: i128,
    /// Always after a whole line.
    offset: u64,
    /// The bytes before `offset`, which tell a file that was written anew from one that grew.
    tail: Vec<u8>,
    calls: Vec<ToolCallEntry<Extra>>,
    place_by_id: HashMap<String, usize>,
}

impl<Extra> ToolCallCursor<Extra> {
    fn new() -> Self {
        Self {
            inode: 0,
            modified_ns: 0,
            offset: 0,
            tail: Vec::new(),
            calls: Vec::new(),
            place_by_id: HashMap::new(),
        }
    }

    /// Adds a call, unless one with its id is there. A call without an id is always added.
    pub fn add(&mut self, call_id: &str, entry: ToolCallEntry<Extra>) {
        if !call_id.is_empty() {
            if self.place_by_id.contains_key(call_id) {
                return;
            }
            self.place_by_id
                .insert(call_id.to_owned(), self.calls.len());
        }
        self.calls.push(entry);
    }

    /// The call a result belongs to.
    pub fn call_mut(&mut self, call_id: &str) -> Option<&mut ToolCallEntry<Extra>> {
        self.calls.get_mut(*self.place_by_id.get(call_id)?)
    }

    /// How far the file is read.
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }

    #[must_use]
    pub fn calls(&self) -> &[ToolCallEntry<Extra>] {
        &self.calls
    }

    /// The calls of a span of time. A call without a time is in every span that has no end.
    pub fn calls_in(&self, window: CallWindow) -> impl Iterator<Item = &ToolCallEntry<Extra>> {
        let since = window.since_ms.filter(|since| since.is_finite());
        let until = window.until_ms.filter(|until| until.is_finite());
        self.calls.iter().filter(move |call| {
            since.is_none_or(|since| call.timestamp_ms >= since)
                && until.is_none_or(|until| call.timestamp_ms < until)
        })
    }

    /// How often each tool was called, or `None` for a span with no call.
    #[must_use]
    pub fn tool_counts_in(&self, window: CallWindow) -> Option<TranscriptToolCounts> {
        let mut by_tool: IndexMap<&str, (u64, Option<Number>)> = IndexMap::new();
        let mut tool_call_count = 0;
        for call in self.calls_in(window) {
            tool_call_count += 1;
            let (count, tokens) = by_tool.entry(&call.tool_name).or_default();
            *count += 1;
            if let Some(result) = call.result_tokens {
                *tokens.get_or_insert(Number::ZERO) += result;
            }
        }
        let stat =
            |(tool_name, (count, result_tokens)): (&str, (u64, Option<Number>))| PerToolStat {
                tool_name: tool_name.to_owned(),
                call_count: Number::new(count as f64),
                total_duration_ms: Number::ZERO,
                interrupted_count: Number::ZERO,
                waited_count: None,
                cost_usd: None,
                input_tokens: None,
                output_tokens: None,
                result_tokens,
            };
        (tool_call_count > 0).then(|| TranscriptToolCounts {
            tool_call_count: Number::new(f64::from(tool_call_count)),
            tool_breakdown: by_tool.into_iter().map(stat).collect(),
        })
    }

    /// The tokens of each tool's results. A tool without a result yet is not in it.
    #[must_use]
    pub fn result_tokens_in(&self, window: CallWindow) -> IndexMap<String, Number> {
        let mut by_tool = IndexMap::new();
        for call in self.calls_in(window) {
            if let Some(result) = call.result_tokens {
                *by_tool
                    .entry(call.tool_name.clone())
                    .or_insert(Number::ZERO) += result;
            }
        }
        by_tool
    }
}

/// `since_ms <= time < until_ms`. A side that is missing is open.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CallWindow {
    pub since_ms: Option<f64>,
    pub until_ms: Option<f64>,
}

/// The time of a record in milliseconds, or infinity when it has none. A time without a zone is in `zone`, the
/// computer's own.
#[must_use]
pub fn tool_call_timestamp_ms(timestamp: Option<&Value>, zone: &TimeZone) -> f64 {
    let time = timestamp.and_then(Value::as_str);
    time.and_then(|text| parse_date(text, zone))
        .map_or(f64::INFINITY, |time| time as f64)
}

/// How an agent's reader takes one line.
pub type ApplyLine<Extra> = fn(&mut ToolCallCursor<Extra>, &str);

/// The cursors of one agent, one for each conversation file. The app holds one of these for each agent.
#[derive(Debug)]
pub struct ToolCallCursors<Extra = ()> {
    apply_line: ApplyLine<Extra>,
    by_path: Mutex<IndexMap<String, ToolCallCursor<Extra>>>,
    /// One lock for each path that is being read, so reads of one file take turns.
    reading: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl<Extra> ToolCallCursors<Extra> {
    #[must_use]
    pub fn new(apply_line: ApplyLine<Extra>) -> Self {
        Self {
            apply_line,
            by_path: Mutex::default(),
            reading: Mutex::default(),
        }
    }

    /// Reads on to the end of the file and answers `view` from its cursor. `None` when the read failed.
    pub fn read<Seen>(
        &self,
        disk: &dyn Disk,
        path: &str,
        view: impl FnOnce(&ToolCallCursor<Extra>) -> Option<Seen>,
    ) -> Option<Seen> {
        let turn = Arc::clone(locked(&self.reading).entry(path.to_owned()).or_default());
        let seen = {
            let _turn = locked(&turn);
            let cursor = locked(&self.by_path).shift_remove(path);
            self.advanced(disk, path, cursor).ok().and_then(|cursor| {
                let seen = view(&cursor);
                self.retain(path, cursor);
                seen
            })
        };
        let mut reading = locked(&self.reading);
        // Only this read and the map hold it, so nobody waits.
        if Arc::strong_count(&turn) == 2 {
            reading.remove(path);
        }
        seen
    }

    /// Puts the cursor back as the newest. The newest stays however large it is, because it is the one that is
    /// asked for again.
    fn retain(&self, path: &str, cursor: ToolCallCursor<Extra>) {
        let options = BoundedLruOptions {
            limit: CURSOR_LIMIT,
            byte_budget: CURSOR_BYTE_BUDGET,
            size_of: |held: &ToolCallCursor<Extra>| held.calls.len() as u64 * BYTES_PER_CALL,
            min_retained: 1,
        };
        touch_bounded(
            &mut locked(&self.by_path),
            path.to_owned(),
            cursor,
            &options,
        );
    }

    fn advanced(
        &self,
        disk: &dyn Disk,
        path: &str,
        cursor: Option<ToolCallCursor<Extra>>,
    ) -> io::Result<ToolCallCursor<Extra>> {
        // A plain `stat` has no file number on Windows.
        let stat = disk.identity(path)?;
        let is_unchanged = |cursor: &ToolCallCursor<Extra>| {
            stat.size == cursor.offset
                && stat.modified_ns == cursor.modified_ns
                && stat.inode == cursor.inode
        };
        let cursor = match cursor {
            Some(cursor) if is_unchanged(&cursor) => return Ok(cursor),
            cursor => cursor,
        };
        let file = disk.open(path)?;
        let mut cursor = match cursor {
            Some(cursor)
                if stat.size >= cursor.offset
                    && stat.modified_ns >= cursor.modified_ns
                    && stat.inode == cursor.inode
                    && read_tail(&*file, cursor.offset)? == cursor.tail =>
            {
                cursor
            }
            _ => ToolCallCursor::new(),
        };
        cursor.offset = for_each_complete_line(&*file, path, cursor.offset, stat.size, |line| {
            (self.apply_line)(&mut cursor, line);
        })?;
        cursor.tail = read_tail(&*file, cursor.offset)?;
        cursor.inode = stat.inode;
        cursor.modified_ns = stat.modified_ns;
        Ok(cursor)
    }
}

/// Nothing here can panic while it holds a lock and leave half a change.
fn locked<Held>(mutex: &Mutex<Held>) -> MutexGuard<'_, Held> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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

/// Hands over every whole line between two places of a file, without the empty ones, and returns the place after
/// the last one. A last line without a line end counts only when it is whole JSON, because the agent may still
/// be writing it.
///
/// # Errors
/// When the file cannot be read, or got shorter meanwhile.
pub fn for_each_complete_line(
    file: &dyn OpenFile,
    path: &str,
    start_byte: u64,
    end_byte: u64,
    mut on_line: impl FnMut(&str),
) -> io::Result<u64> {
    let mut position = start_byte;
    let mut consumed_to = start_byte;
    // The start of a line whose end is not read yet.
    let mut pending: Vec<u8> = Vec::new();
    while position < end_byte {
        let length = TOOL_CALL_READ_CHUNK_BYTES.min(end_byte - position);
        let chunk = file.read_at(position, usize::try_from(length).unwrap_or(usize::MAX))?;
        let read = chunk.len() as u64;
        if read < length {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("short read on {path}: expected {length} bytes, got {read}"),
            ));
        }
        position += read;
        for part in chunk.split_inclusive(|byte| *byte == b'\n') {
            let Some(line) = part.strip_suffix(b"\n") else {
                pending.extend_from_slice(part);
                break;
            };
            consumed_to += (pending.len() + part.len()) as u64;
            if pending.is_empty() {
                if !line.is_empty() {
                    on_line(&text_of(line));
                }
            } else {
                pending.extend_from_slice(line);
                on_line(&text_of(&pending));
                pending.clear();
            }
        }
    }
    if !pending.is_empty() {
        let last = text_of(&pending);
        if js::parse_json(&last).is_some() {
            on_line(&last);
            consumed_to += pending.len() as u64;
        }
    }
    Ok(consumed_to)
}
