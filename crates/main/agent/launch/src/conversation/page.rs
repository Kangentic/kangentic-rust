//! One page of a conversation file's history, for the Conversation view.
//!
//! A cursor is the byte a line starts at. A page covers whole lines, so pages that follow each other cover the
//! file with no line read twice or skipped. A line longer than a page is passed over.

use kangentic_shared_types::{
    Number, TranscriptEntry, TranscriptEntryOrigin, TranscriptHistoryPage, TranscriptPageDirection,
    TranscriptPageUnavailableReason,
};
use sha1::{Digest, Sha1};

use super::scan::{JsonlWindow, JsonlWindowOptions, count_newlines_before, read_jsonl_window};
use super::truncation::TruncatedHistory;
use crate::disk::Disk;

/// How long one page may take.
pub const PAGE_READ_BUDGET_MS: i64 = 4_000;

const SOURCE_TOKEN_BYTES: usize = 4096;
/// How much a page passes over in lines that are longer than a page.
const SKIP_BUDGET_BYTES: u64 = 256 * 1024 * 1024;
/// How many windows without an entry a page walks through.
const MAX_EMPTY_WINDOWS: usize = 4;

/// The start of a line. `line` is its number, for an agent whose entries are named by their line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonlCursor {
    pub byte: u64,
    pub line: Option<i64>,
}

impl JsonlCursor {
    #[must_use]
    pub fn encode(self) -> String {
        match self.line {
            Some(line) => format!("j:{}:{line}", self.byte),
            None => format!("j:{}", self.byte),
        }
    }

    #[must_use]
    pub fn decode(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix("j:")?.split(':');
        let byte = digits(parts.next()?)?;
        let line = match parts.next() {
            Some(line) => Some(i64::try_from(digits(line)?).unwrap_or(i64::MAX)),
            None => None,
        };
        parts.next().is_none().then_some(Self { byte, line })
    }
}

/// `/^\d+$/` as a number. One that is too large is past the end of every file either way.
fn digits(text: &str) -> Option<u64> {
    let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().unwrap_or(u64::MAX))
}

/// One whole line, without its line end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonlLine<'text> {
    pub text: &'text str,
    /// Where it starts in the file. After bytes that are no text it is too high, because each of them reads as
    /// a character of three bytes. The original has the same drift.
    pub byte: u64,
    /// Its number, when the page counts lines.
    pub line: Option<i64>,
}

/// The lines of a window. Empty ones count.
#[must_use]
pub fn split_jsonl_lines(
    text: &str,
    start_byte: u64,
    first_line: Option<i64>,
) -> Vec<JsonlLine<'_>> {
    let mut byte = start_byte;
    let mut line = first_line;
    text.split_inclusive('\n')
        .map(|segment| {
            let without_newline = segment.strip_suffix('\n').unwrap_or(segment);
            let split = JsonlLine {
                text: without_newline
                    .strip_suffix('\r')
                    .unwrap_or(without_newline),
                byte,
                line,
            };
            byte += segment.len() as u64;
            line = line.map(|line| line.saturating_add(1));
            split
        })
        .collect()
}

/// Says where the record of `entries` starts in its file.
pub fn stamp_origin(entries: &mut [TranscriptEntry], conversation_id: &str, position: u64) {
    for entry in entries {
        let place = TranscriptEntryOrigin {
            conversation_id: conversation_id.to_owned(),
            position: number(position),
        };
        match entry {
            TranscriptEntry::User { origin, .. }
            | TranscriptEntry::Assistant { origin, .. }
            | TranscriptEntry::ToolResult { origin, .. }
            | TranscriptEntry::System { origin, .. } => *origin = Some(place),
            TranscriptEntry::Unknown(value) => {
                if let (Some(entry), Ok(place)) =
                    (value.as_object_mut(), serde_json::to_value(place))
                {
                    entry.insert("origin".to_owned(), place);
                }
            }
        }
    }
}

/// Where the history before a window can be read. An agent passes the same `count_lines` here and to
/// [`read_jsonl_history_page`], or a page names its entries otherwise than the window does.
#[must_use]
pub fn jsonl_earlier_history(
    conversation_id: &str,
    window: &JsonlWindow,
    count_lines: bool,
) -> TruncatedHistory {
    let line = i64::try_from(window.omitted_line_count).unwrap_or(i64::MAX);
    TruncatedHistory {
        conversation_id: conversation_id.to_owned(),
        cursor: JsonlCursor {
            byte: window.start_byte,
            line: count_lines.then_some(line),
        }
        .encode(),
    }
}

/// Tells one file from another that takes its place: a hash of its start. `None` when it cannot be read.
pub fn jsonl_source_token(disk: &dyn Disk, path: &str) -> Option<String> {
    let start = disk.open(path).ok()?.read_at(0, SOURCE_TOKEN_BYTES).ok()?;
    let hash = Sha1::digest(&start);
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(format!("jsonl:{hex}"))
}

/// Which page to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptPageReadRequest {
    pub direction: TranscriptPageDirection,
    /// For `Before` and `After`.
    pub cursor: Option<String>,
    /// For `Around`.
    pub position: Option<u64>,
    /// Where a forward page stops.
    pub until_position: Option<u64>,
    pub max_bytes: u64,
    /// The file the cursor belongs to.
    pub source_token: Option<String>,
    /// Only the times and places of the entries are needed, so lines are not counted.
    pub probe: bool,
}

/// A page, without the conversation it is of. The caller knows that.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptPage {
    pub source_token: String,
    pub start_cursor: String,
    pub end_cursor: String,
    pub start_position: u64,
    pub end_position: u64,
    pub total_position: u64,
    pub reached_start: bool,
    pub reached_end: bool,
    pub entries: Vec<TranscriptEntry>,
}

impl TranscriptPage {
    #[must_use]
    pub fn of_conversation(self, conversation_id: String) -> TranscriptHistoryPage {
        TranscriptHistoryPage {
            conversation_id,
            source_token: self.source_token,
            start_cursor: self.start_cursor,
            end_cursor: self.end_cursor,
            start_position: number(self.start_position),
            end_position: number(self.end_position),
            total_position: number(self.total_position),
            reached_start: self.reached_start,
            reached_end: self.reached_end,
            entries: self.entries,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptPageRead {
    Page(TranscriptPage),
    /// The file is another one, or got shorter, since the cursor was made.
    Reset,
    Unavailable(TranscriptPageUnavailableReason),
}

const READ_FAILED: TranscriptPageRead =
    TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::ReadFailed);
const TOO_LARGE: TranscriptPageRead =
    TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::RecordTooLarge);

/// The conversation file a page is read from, and how.
pub struct JsonlHistory<'source> {
    pub disk: &'source dyn Disk,
    pub path: &'source str,
    /// The time in milliseconds, which bounds a page that finds no whole line.
    pub now_ms: &'source dyn Fn() -> i64,
    /// Whether the agent's entries are named by their line.
    pub count_lines: bool,
}

/// Reads one page. `parse_lines` makes entries of whole lines, each with its origin.
pub fn read_jsonl_history_page(
    history: &JsonlHistory<'_>,
    request: &TranscriptPageReadRequest,
    parse_lines: &mut dyn FnMut(&[JsonlLine<'_>]) -> Vec<TranscriptEntry>,
) -> TranscriptPageRead {
    let &JsonlHistory {
        disk,
        path,
        now_ms,
        count_lines,
    } = history;
    let Ok(stat) = disk.stat(path) else {
        return TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing);
    };
    let Some(source_token) = jsonl_source_token(disk, path) else {
        return READ_FAILED;
    };
    let asked_token = request
        .source_token
        .as_ref()
        .filter(|token| !token.is_empty());
    if asked_token.is_some_and(|token| *token != source_token) {
        return TranscriptPageRead::Reset;
    }
    let max_bytes = request.max_bytes.max(1);
    let until = request.until_position.unwrap_or(stat.size).min(stat.size);
    let reader = PageReader {
        disk,
        path,
        size: stat.size,
        until,
        max_bytes,
        now_ms,
        deadline: now_ms() + PAGE_READ_BUDGET_MS,
        count_lines: count_lines && !request.probe,
        parse_lines,
        source_token,
        collected: Vec::new(),
        skipped_bytes: 0,
        has_skipped: false,
    };
    if request.direction == TranscriptPageDirection::Around {
        let target = request.position.unwrap_or(0).min(until);
        let read_from = target
            .saturating_sub(max_bytes / 2)
            .min(until.saturating_sub(max_bytes));
        return reader.read_forward(None, read_from);
    }
    let cursor = request.cursor.as_deref().and_then(JsonlCursor::decode);
    let Some(cursor) = cursor.filter(|cursor| cursor.byte <= stat.size) else {
        return TranscriptPageRead::Reset;
    };
    if request.direction == TranscriptPageDirection::Before {
        reader.read_before(cursor)
    } else {
        // From the line end before, which the window drops.
        reader.read_forward(Some(cursor), cursor.byte.saturating_sub(1))
    }
}

struct CollectedWindow {
    text: String,
    start_byte: u64,
    entries: Vec<TranscriptEntry>,
    /// `None` when its lines were read without their numbers.
    first_line: Option<i64>,
}

struct PageReader<'read> {
    disk: &'read dyn Disk,
    path: &'read str,
    size: u64,
    until: u64,
    max_bytes: u64,
    now_ms: &'read dyn Fn() -> i64,
    deadline: i64,
    count_lines: bool,
    parse_lines: &'read mut dyn FnMut(&[JsonlLine<'_>]) -> Vec<TranscriptEntry>,
    source_token: String,
    /// In the order of the file.
    collected: Vec<CollectedWindow>,
    skipped_bytes: u64,
    has_skipped: bool,
}

impl PageReader<'_> {
    fn read_before(mut self, cursor: JsonlCursor) -> TranscriptPageRead {
        let mut end = cursor.byte;
        // The number of the line at `end`, while nothing was skipped.
        let mut line_at_end = cursor.line.filter(|_| self.count_lines);
        let mut empty_windows = 0;
        let mut is_first = true;
        while end > 0 {
            if self.is_late() {
                return TOO_LARGE;
            }
            let start = end.saturating_sub(self.max_bytes);
            let Some(window) = self.window(start, end - start) else {
                return READ_FAILED;
            };
            let holds_no_line = window.end_byte == window.start_byte;
            if is_first && !holds_no_line && window.end_byte != end {
                return TranscriptPageRead::Reset;
            }
            is_first = false;
            if holds_no_line {
                line_at_end = None;
                if !self.skip(end - start) {
                    return TOO_LARGE;
                }
                end = start;
                continue;
            }
            let first_line = line_at_end.map(|line| line - lines_in(&window.text));
            line_at_end = first_line;
            end = window.start_byte;
            let has_entries = self.collect(window, first_line);
            if has_entries {
                break;
            }
            empty_windows += 1;
            if empty_windows >= MAX_EMPTY_WINDOWS {
                break;
            }
        }
        self.collected.reverse();

        let start_position = self
            .collected
            .first()
            .map_or(end, |window| window.start_byte);
        let start_line = self.count_lines.then(|| match cursor.line {
            Some(line) if !self.has_skipped => line - self.collected_lines(),
            _ => self.lines_before(start_position),
        });
        let end_line = self.count_lines.then(|| {
            cursor
                .line
                .unwrap_or_else(|| self.lines_before(cursor.byte))
        });
        let edges = Edges {
            start: JsonlCursor {
                byte: start_position,
                line: start_line,
            },
            end: JsonlCursor {
                byte: cursor.byte,
                line: end_line,
            },
        };
        self.page(edges, start_line)
    }

    fn read_forward(
        mut self,
        cursor: Option<JsonlCursor>,
        mut read_from: u64,
    ) -> TranscriptPageRead {
        let mut start_position = cursor.map(|cursor| cursor.byte);
        let mut end = start_position.unwrap_or(read_from);
        let cursor_line = cursor.and_then(|cursor| cursor.line);
        // The number of the next window's first line, while nothing was skipped.
        let mut line_at_next = cursor_line.filter(|_| self.count_lines);
        let mut empty_windows = 0;
        let mut is_first = true;
        while end < self.until {
            if self.is_late() {
                return TOO_LARGE;
            }
            let length = self.max_bytes.min(self.until - read_from);
            let Some(window) = self.window(read_from, length) else {
                return READ_FAILED;
            };
            let holds_no_line = window.end_byte == window.start_byte;
            let starts_elsewhere = cursor.is_some_and(|cursor| window.start_byte != cursor.byte);
            if is_first && starts_elsewhere && !holds_no_line {
                return TranscriptPageRead::Reset;
            }
            if is_first {
                start_position.get_or_insert(window.start_byte);
            }
            is_first = false;
            if holds_no_line {
                line_at_next = None;
                if !self.skip(window.next_byte_offset.saturating_sub(read_from)) {
                    return TOO_LARGE;
                }
                if window.next_byte_offset <= read_from {
                    break;
                }
                read_from = window.next_byte_offset;
                // The window that dropped the end of the long line starts at the next line.
                end = end.max(window.end_byte);
                continue;
            }
            if self.count_lines
                && !self.has_skipped
                && self.collected.is_empty()
                && line_at_next.is_none()
            {
                line_at_next = Some(self.lines_before(window.start_byte));
            }
            let first_line = line_at_next;
            line_at_next = line_at_next.map(|line| line.saturating_add(lines_in(&window.text)));
            end = window.end_byte;
            let has_entries = self.collect(window, first_line);
            if has_entries {
                break;
            }
            empty_windows += 1;
            if empty_windows >= MAX_EMPTY_WINDOWS {
                break;
            }
            read_from = end.saturating_sub(1);
        }

        let start_position = start_position.unwrap_or(end);
        let end_position = end.max(start_position).min(self.size);
        let first = self.collected.first();
        let first_window_start = first.map_or(end_position, |window| window.start_byte);
        let known_line = first.and_then(|window| window.first_line).or_else(|| {
            let is_at_cursor = cursor.is_some_and(|cursor| cursor.byte == first_window_start);
            cursor_line.filter(|_| is_at_cursor && !self.has_skipped)
        });
        let start_line = self
            .count_lines
            .then(|| known_line.unwrap_or_else(|| self.lines_before(first_window_start)));
        let end_line = start_line.map(|start_line| {
            if self.has_skipped {
                self.lines_before(end_position)
            } else {
                start_line.saturating_add(self.collected_lines())
            }
        });
        // The original keeps the number a cursor came with, even for a page that counts no lines.
        let start_cursor_line = cursor_line.or_else(|| {
            let start_line = start_line?;
            Some(if start_position == first_window_start {
                start_line
            } else {
                self.lines_before(start_position)
            })
        });
        let edges = Edges {
            start: JsonlCursor {
                byte: start_position,
                line: start_cursor_line,
            },
            end: JsonlCursor {
                byte: end_position,
                line: end_line,
            },
        };
        self.page(edges, start_line)
    }

    fn is_late(&self) -> bool {
        (self.now_ms)() > self.deadline
    }

    /// `None` when the file cannot be read.
    fn window(&self, start_byte: u64, max_bytes: u64) -> Option<JsonlWindow> {
        let options = JsonlWindowOptions {
            start_byte: Some(start_byte),
            max_bytes,
            count_omitted_lines: false,
        };
        let window = read_jsonl_window(self.disk, self.path, options);
        (window.total_bytes > 0).then_some(window)
    }

    /// Whether the page may go on after it passed over this much.
    fn skip(&mut self, bytes: u64) -> bool {
        self.has_skipped = true;
        self.skipped_bytes += bytes;
        self.skipped_bytes <= SKIP_BUDGET_BYTES
    }

    /// Whether the window had an entry.
    fn collect(&mut self, window: JsonlWindow, first_line: Option<i64>) -> bool {
        let lines = split_jsonl_lines(&window.text, window.start_byte, first_line);
        let entries = (self.parse_lines)(&lines);
        let has_entries = !entries.is_empty();
        self.collected.push(CollectedWindow {
            start_byte: window.start_byte,
            text: window.text,
            entries,
            first_line,
        });
        has_entries
    }

    fn collected_lines(&self) -> i64 {
        self.collected
            .iter()
            .map(|window| lines_in(&window.text))
            .sum()
    }

    fn lines_before(&self, byte: u64) -> i64 {
        i64::try_from(count_newlines_before(self.disk, self.path, byte)).unwrap_or(i64::MAX)
    }

    fn page(mut self, edges: Edges, start_line: Option<i64>) -> TranscriptPageRead {
        let is_unnumbered = self
            .collected
            .iter()
            .any(|window| window.first_line.is_none());
        let collected = std::mem::take(&mut self.collected);
        let entries = if self.count_lines && is_unnumbered {
            self.renumbered(&collected, start_line.unwrap_or(0))
        } else {
            collected
                .into_iter()
                .flat_map(|window| window.entries)
                .collect()
        };
        TranscriptPageRead::Page(TranscriptPage {
            source_token: self.source_token,
            start_cursor: edges.start.encode(),
            end_cursor: edges.end.encode(),
            start_position: edges.start.byte,
            end_position: edges.end.byte,
            total_position: self.size,
            reached_start: edges.start.byte == 0,
            reached_end: edges.end.byte >= self.until,
            entries,
        })
    }

    /// Reads the windows again with the numbers of their lines, which a skipped line had hidden.
    fn renumbered(
        &mut self,
        collected: &[CollectedWindow],
        start_line: i64,
    ) -> Vec<TranscriptEntry> {
        let mut line = start_line;
        let mut entries = Vec::new();
        for window in collected {
            let lines = split_jsonl_lines(&window.text, window.start_byte, Some(line));
            entries.extend((self.parse_lines)(&lines));
            line = line.saturating_add(lines_in(&window.text));
        }
        entries
    }
}

struct Edges {
    start: JsonlCursor,
    end: JsonlCursor,
}

/// How many lines the text has. A last one without a line end counts.
fn lines_in(text: &str) -> i64 {
    i64::try_from(text.split_inclusive('\n').count()).unwrap_or(i64::MAX)
}

/// A place in a file as JavaScript has it. No file is large enough to lose a digit.
fn number(position: u64) -> Number {
    Number::new(position as f64)
}
