//! Bounded reads of an agent's conversation files.
//!
//! A conversation has no largest size, so nothing here holds a whole one except [`read_whole_file`].

use std::io;
use std::ops::ControlFlow;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_print::parse_json_line;
use kangentic_agent_common::files::EntryKind;
use kangentic_shared_domain::json_view::{RecordView, read_record};
use serde_json::{Map, Value};

use crate::disk::{Disk, entries_in_order, names_in_order, text_of};
use crate::js;

/// How much of a conversation's start or end is read to find its model.
pub const SESSION_SCAN_HEAD_BYTES: u64 = 256 * 1024;

const NEWLINE: u8 = b'\n';
const COUNT_CHUNK_BYTES: u64 = 1024 * 1024;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

/// Something in a folder, by when it changed last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedEntry {
    pub full_path: String,
    /// In nanoseconds since 1970, or 0 when the disk does not say.
    pub modified_ns: i128,
}

/// How [`list_most_recent_dirs`] ranks.
#[derive(Debug, Clone, Copy, Default)]
pub struct MostRecentDirs<'a> {
    /// Rank a folder by when this path in it changed.
    pub mtime_subpath: Option<&'a str>,
    /// Leave out a folder whose time cannot be read.
    pub require_mtime_subpath: bool,
}

/// The folders in a folder, the last changed first. None when it cannot be read.
pub fn list_most_recent_dirs(
    disk: &dyn Disk,
    platform: Platform,
    parent: &str,
    max_entries: usize,
    options: MostRecentDirs<'_>,
) -> Vec<RankedEntry> {
    let entries = entries_in_order(disk, platform, parent);
    let entries = entries.unwrap_or_default().into_iter();
    let folders = entries.filter(|(_, kind)| *kind == EntryKind::Directory);
    let ranked = folders.map(|(name, _)| {
        let full_path = platform.join(&[parent, &name]);
        let subpath = options.mtime_subpath.filter(|subpath| !subpath.is_empty());
        let modified_ns = modified_ns(
            disk,
            &match subpath {
                Some(subpath) => platform.join(&[&full_path, subpath]),
                None => full_path.clone(),
            },
        );
        RankedEntry {
            full_path,
            modified_ns,
        }
    });
    let is_kept = |entry: &RankedEntry| !options.require_mtime_subpath || entry.modified_ns > 0;
    most_recent(ranked.filter(is_kept).collect(), max_entries)
}

/// The files `is_wanted` names in a folder, the last changed first. None when it cannot be read.
pub fn list_most_recent_files(
    disk: &dyn Disk,
    platform: Platform,
    folder: &str,
    is_wanted: impl Fn(&str) -> bool,
    max_entries: usize,
) -> Vec<RankedEntry> {
    let names = names_in_order(disk, platform, folder);
    let names = names.unwrap_or_default().into_iter();
    let ranked = names.filter(|name| is_wanted(name)).map(|name| {
        let full_path = platform.join(&[folder, &name]);
        let modified_ns = modified_ns(disk, &full_path);
        RankedEntry {
            full_path,
            modified_ns,
        }
    });
    most_recent(ranked.collect(), max_entries)
}

fn modified_ns(disk: &dyn Disk, path: &str) -> i128 {
    disk.stat(path).map_or(0, |stat| stat.modified_ns)
}

fn most_recent(mut entries: Vec<RankedEntry>, max_entries: usize) -> Vec<RankedEntry> {
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.modified_ns));
    entries.truncate(max_entries);
    entries
}

/// The start of a file, at most `max_bytes` of it. Empty when it cannot be read.
pub fn read_head_bytes(disk: &dyn Disk, path: &str, max_bytes: u64) -> String {
    let read = || {
        let file = disk.open(path)?;
        file.read_at(0, length_of(file.size()?.min(max_bytes)))
    };
    read().map(|bytes| text_of(&bytes)).unwrap_or_default()
}

/// The end of a file, at most `max_bytes` of it, from the start of a line on. Empty when it cannot be read.
///
/// A part with no line end in it comes back as it is, so it starts in the middle of a line.
pub fn read_tail_bytes(disk: &dyn Disk, path: &str, max_bytes: u64) -> String {
    tail_bytes(disk, path, max_bytes).unwrap_or_default()
}

fn tail_bytes(disk: &dyn Disk, path: &str, max_bytes: u64) -> io::Result<String> {
    let file = disk.open(path)?;
    let size = file.size()?;
    let length = size.min(max_bytes);
    if length == 0 {
        return Ok(String::new());
    }
    let position = size - length;
    if position == 0 {
        return Ok(text_of(&file.read_at(0, length_of(length))?));
    }
    // The byte before says whether the first line is whole.
    let bytes = file.read_at(position - 1, length_of(length + 1))?;
    let Some((before, bytes)) = bytes.split_first() else {
        return Ok(String::new());
    };
    let text = text_of(bytes);
    if *before == NEWLINE {
        return Ok(text);
    }
    Ok(match text.split_once('\n') {
        Some((_, whole_lines)) => whole_lines.to_owned(),
        None => text,
    })
}

/// Some whole lines of a file, and what is around them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JsonlWindow {
    /// Empty when the file cannot be read.
    pub text: String,
    /// Where the text starts in the file.
    pub start_byte: u64,
    /// The [`JsonlWindowOptions::start_byte`] of the next window. Mid-file it is the line end before that
    /// window's first line, because a window drops everything up to its first line end.
    pub next_byte_offset: u64,
    /// Where the text ends in the file.
    pub end_byte: u64,
    /// The bytes before the text.
    pub omitted_bytes: u64,
    /// The lines before the text, or 0 when nobody asked for them.
    pub omitted_line_count: u64,
    /// The size of the file, or 0 when it cannot be read.
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonlWindowOptions {
    /// `None` for the end of the file.
    pub start_byte: Option<u64>,
    pub max_bytes: u64,
    /// For an agent whose entries are named by their line. It reads the file from its start.
    pub count_omitted_lines: bool,
}

/// The line ends before `end_byte`, or 0 when the file cannot be read.
pub fn count_newlines_before(disk: &dyn Disk, path: &str, end_byte: u64) -> u64 {
    let count = || {
        let file = disk.open(path)?;
        let mut position = 0;
        let mut newlines = 0;
        while position < end_byte {
            let bytes = file.read_at(
                position,
                length_of((end_byte - position).min(COUNT_CHUNK_BYTES)),
            )?;
            if bytes.is_empty() {
                break;
            }
            newlines += bytes.iter().filter(|byte| **byte == NEWLINE).count() as u64;
            position += bytes.len() as u64;
        }
        io::Result::Ok(newlines)
    };
    if end_byte == 0 {
        return 0;
    }
    count().unwrap_or(0)
}

/// Reads whole lines, at most `max_bytes` of them.
pub fn read_jsonl_window(disk: &dyn Disk, path: &str, options: JsonlWindowOptions) -> JsonlWindow {
    jsonl_window(disk, path, options).unwrap_or_default()
}

fn jsonl_window(
    disk: &dyn Disk,
    path: &str,
    options: JsonlWindowOptions,
) -> io::Result<JsonlWindow> {
    let file = disk.open(path)?;
    let size = file.size()?;
    if size == 0 {
        return Ok(JsonlWindow::default());
    }
    let lines_before = |byte| {
        if options.count_omitted_lines {
            count_newlines_before(disk, path, byte)
        } else {
            0
        }
    };
    let requested_start = options
        .start_byte
        .unwrap_or_else(|| size.saturating_sub(options.max_bytes));
    if requested_start >= size {
        return Ok(JsonlWindow {
            text: String::new(),
            start_byte: size,
            next_byte_offset: size,
            end_byte: size,
            omitted_bytes: size,
            omitted_line_count: lines_before(size),
            total_bytes: size,
        });
    }
    let length = options.max_bytes.min(size - requested_start);
    if length == 0 {
        return Ok(JsonlWindow::default());
    }
    let bytes = file.read_at(requested_start, length_of(length))?;
    // Every place is counted in bytes. A window can start inside a character, and the text of such a start is
    // longer than its bytes.
    let is_newline = |byte: &u8| *byte == NEWLINE;
    let slice_start = if requested_start > 0 {
        bytes
            .iter()
            .position(is_newline)
            .map_or(bytes.len(), |end| end + 1)
    } else {
        0
    };
    let mut slice_end = bytes.len();
    let mut next_byte_offset = requested_start + slice_end as u64;
    if next_byte_offset < size {
        match bytes.iter().rposition(is_newline) {
            Some(last) if last >= slice_start => {
                slice_end = last + 1;
                next_byte_offset = requested_start + last as u64;
            }
            // One line that is longer than the window. It is skipped.
            _ => slice_end = slice_start,
        }
    }
    let start_byte = requested_start + slice_start as u64;
    Ok(JsonlWindow {
        text: text_of(&bytes[slice_start..slice_end]),
        start_byte,
        next_byte_offset,
        end_byte: requested_start + slice_end as u64,
        omitted_bytes: start_byte,
        omitted_line_count: lines_before(start_byte),
        total_bytes: size,
    })
}

/// Hands over every record of a file with the number of its line, without holding the file.
///
/// `true` only when the file was read to its end, so a sum over all records knows that it has them all.
///
/// A bug kept from the original: its line reader also ends a line at U+2028 and U+2029, which JSON may hold as
/// they are, so a record with one of them is lost.
pub fn stream_jsonl_records(
    disk: &dyn Disk,
    path: &str,
    mut on_record: impl FnMut(Map<String, Value>, u64) -> ControlFlow<()>,
) -> bool {
    stream_lines(disk, path, |line, index| match js::parse_json(line) {
        Some(Value::Object(record)) => on_record(record, index),
        _ => ControlFlow::Continue(()),
    })
}

/// [`stream_jsonl_records`] for a caller that keeps nothing of a record, which copies less.
pub fn stream_jsonl_views(
    disk: &dyn Disk,
    path: &str,
    mut on_record: impl FnMut(&RecordView<'_>, u64) -> ControlFlow<()>,
) -> bool {
    stream_lines(disk, path, |line, index| {
        read_record(line, |record| on_record(record, index)).unwrap_or(ControlFlow::Continue(()))
    })
}

fn stream_lines(
    disk: &dyn Disk,
    path: &str,
    mut read: impl FnMut(&str, u64) -> ControlFlow<()>,
) -> bool {
    let Ok(file) = disk.open(path) else {
        return false;
    };
    let mut line_index = 0;
    let mut on_line = |line: &[u8]| {
        let index = line_index;
        line_index += 1;
        read(&String::from_utf8_lossy(line), index)
    };
    let mut position = 0;
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let Ok(bytes) = file.read_at(position, STREAM_CHUNK_BYTES) else {
            return false;
        };
        let is_end = bytes.is_empty();
        position += bytes.len() as u64;
        // A line end is at most three bytes long, so two of them may already be here.
        let mut searched = pending.len().saturating_sub(2);
        pending.extend_from_slice(&bytes);
        let mut line_start = 0;
        while let Some((end, next)) = line_end(&pending, searched, is_end) {
            if on_line(&pending[line_start..end]).is_break() {
                return false;
            }
            line_start = next;
            searched = next;
        }
        pending.drain(..line_start);
        if is_end {
            return pending.is_empty() || on_line(&pending).is_continue();
        }
    }
}

/// Where the first line end from `from` on starts and stops. One that the next bytes decide is left for them.
fn line_end(bytes: &[u8], from: usize, is_end: bool) -> Option<(usize, usize)> {
    for (offset, byte) in bytes[from..].iter().enumerate() {
        let index = from + offset;
        match (byte, &bytes[index + 1..]) {
            (b'\n', _) => return Some((index, index + 1)),
            (b'\r', [b'\n', ..]) => return Some((index, index + 2)),
            (b'\r', []) if !is_end => return None,
            (b'\r', _) => return Some((index, index + 1)),
            (0xe2, [0x80, 0xa8 | 0xa9, ..]) => return Some((index, index + 3)),
            _ => {}
        }
    }
    None
}

/// The whole file, or an empty text when it cannot be read. For an agent that keeps a conversation in one JSON
/// document.
pub fn read_whole_file(disk: &dyn Disk, path: &str) -> String {
    disk.read_text(path).unwrap_or_default()
}

/// The records of a text with one on each line. What is no record is left out.
///
/// `drop_last_partial_line` is for the start of a file, where the last line is cut.
#[must_use]
pub fn parse_jsonl_records(text: &str, drop_last_partial_line: bool) -> Vec<Map<String, Value>> {
    let whole_lines = if drop_last_partial_line {
        text.rsplit_once('\n')
            .map_or("", |(whole_lines, _)| whole_lines)
    } else {
        text
    };
    whole_lines
        .split('\n')
        .filter_map(parse_json_line)
        .collect()
}

/// A length that is at most one read, as the memory it takes.
fn length_of(bytes: u64) -> usize {
    usize::try_from(bytes).unwrap_or(usize::MAX)
}
