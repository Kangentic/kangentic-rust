//! `background-shell-transcript.ts`: which background commands Claude says have ended.
//!
//! Claude writes a `<task-notification>` into the conversation when a command it runs in the background ends, or a
//! `Monitor`, which has the same kind of id. While Claude works no hook tells of it, so the end of the conversation's
//! file is read. An agent that ended writes one too, and its id is never one of those asked about.

use std::fmt;
use std::sync::{LazyLock, Mutex};

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::js_regex::JsRegex;

use crate::turns::{Turns, locked};

use crate::claude::transcript::transcript_locator::{
    ClaudeTranscriptLocator, ClaudeTranscriptQuery,
};

const OPENING_TAG: &str = "<task-notification>";
const CLOSING_TAG: &str = "</task-notification>";
const TERMINAL_STATUSES: [&str; 6] = [
    "completed",
    "failed",
    "killed",
    "cancelled",
    "aborted",
    "stopped",
];
const CURSOR_LIMIT: usize = 32;
const NEWLINE: u8 = b'\n';

/// How far back the first read of a conversation looks. A command that ends at once is written about before the app
/// knows its id.
pub const FIRST_READ_LOOKBACK_BYTES: u64 = 1024 * 1024;

/// `/^[\w-]{1,64}$/`
pub(crate) fn is_short_id(id: &str) -> bool {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
    (1..=64).contains(&id.len()) && id.chars().all(is_part)
}

/// What is inside each notification. One ends at its closing tag or at the next opening one, whichever is first, so an
/// id is never paired with the status of another notification.
fn notifications(text: &str) -> impl Iterator<Item = &str> {
    text.split(OPENING_TAG).skip(1).map(|block| {
        block
            .split_once(CLOSING_TAG)
            .map_or(block, |(inside, _)| inside)
    })
}

/// Whether a notification says that the work is over. A `Monitor` that ran out of time has no status and says it in
/// its event. One that goes on has an event too, with anything in it.
fn is_terminal(notification: &str) -> bool {
    static STATUS: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<status>([\w-]{1,32})<\/status>", "g"));
    static MONITOR_IS_OVER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<event>\s*\[Monitor (?:timed out|expired)", ""));
    STATUS
        .captures_iter(notification)
        .filter_map(|status| status.get(1))
        .any(|status| TERMINAL_STATUSES.contains(&status.as_str()))
        || MONITOR_IS_OVER.is_match(notification)
}

/// Every id in a notification that something ended. One can name several.
fn terminated_ids(text: &str) -> Vec<String> {
    static TASK_ID: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<task-id>([\w-]{1,64})<\/task-id>", "g"));
    notifications(text)
        .filter(|notification| is_terminal(notification))
        .flat_map(|notification| TASK_ID.captures_iter(notification))
        .filter_map(|id| Some(id.get(1)?.as_str().to_owned()))
        .collect()
}

/// Where the next read of a file goes on.
#[derive(Debug, Clone, Default)]
struct Cursor {
    byte_offset: u64,
    /// The start of a line whose end is not written yet.
    carry: Vec<u8>,
    /// The first read began in the middle of a line that has not ended. Its rest is not a line of its own.
    inside_partial_line: bool,
}

impl Cursor {
    const fn at(byte_offset: u64) -> Self {
        Self {
            byte_offset,
            carry: Vec::new(),
            inside_partial_line: false,
        }
    }

    const fn inside_a_line_at(byte_offset: u64) -> Self {
        Self {
            byte_offset,
            carry: Vec::new(),
            inside_partial_line: true,
        }
    }

    fn first_of(size: u64) -> Self {
        match size.checked_sub(FIRST_READ_LOOKBACK_BYTES) {
            None | Some(0) => Self::at(0),
            // One byte earlier, so a line that starts right where the part does is kept.
            Some(start) => Self::inside_a_line_at(start - 1),
        }
    }
}

/// Reads on in each conversation from where it stopped. The app has one.
pub struct ClaudeShellNotifications {
    locator: ClaudeTranscriptLocator,
    cursors: Mutex<IndexMap<String, Cursor>>,
    turns: Turns,
}

impl fmt::Debug for ClaudeShellNotifications {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeShellNotifications")
            .finish_non_exhaustive()
    }
}

impl ClaudeShellNotifications {
    #[must_use]
    pub fn new(locator: ClaudeTranscriptLocator) -> Self {
        Self {
            locator,
            cursors: Mutex::default(),
            turns: Turns::default(),
        }
    }

    /// `reportTerminatedBackgroundShells(options)`: those of `shell_ids` that ended since the last call, each once.
    pub fn report_terminated(
        &self,
        query: &ClaudeTranscriptQuery,
        shell_ids: &[String],
    ) -> Vec<String> {
        if shell_ids.is_empty() || !is_short_id(&query.agent_session_id) {
            return Vec::new();
        }
        let path = self.locator.peek(query);
        let terminated = self.turns.take(&path, || self.read_on(&path));
        let mut matched: IndexSet<String> = terminated.into_iter().collect();
        matched.retain(|id| shell_ids.contains(id));
        matched.into_iter().collect()
    }

    fn read_on(&self, path: &str) -> Vec<String> {
        let Ok(stat) = self.locator.machine().disk.stat(path) else {
            locked(&self.cursors).shift_remove(path);
            return Vec::new();
        };
        let known = locked(&self.cursors).get(path).cloned();
        match known {
            // Somebody wrote the file anew, so what is in it is not news.
            Some(cursor) if stat.size < cursor.byte_offset => {
                self.keep(path, Cursor::at(stat.size));
                Vec::new()
            }
            Some(cursor) if stat.size == cursor.byte_offset => Vec::new(),
            known => {
                let cursor = known.unwrap_or_else(|| Cursor::first_of(stat.size));
                self.read_from(path, stat.size, cursor).unwrap_or_default()
            }
        }
    }

    /// `None` when the file cannot be read, and then the next call reads the same part again. `None` as well when all of it
    /// is the rest of the line the first part began in, which is skipped.
    fn read_from(&self, path: &str, size: u64, cursor: Cursor) -> Option<Vec<String>> {
        let file = self.locator.machine().disk.open(path).ok()?;
        let length = usize::try_from(size - cursor.byte_offset).ok()?;
        let mut appended = file.read_at(cursor.byte_offset, length).ok()?;
        // By what was read, which can be less than what is there.
        let byte_offset = cursor.byte_offset + appended.len() as u64;
        if cursor.inside_partial_line {
            let Some(end) = appended.iter().position(|&byte| byte == NEWLINE) else {
                self.keep(path, Cursor::inside_a_line_at(byte_offset));
                return None;
            };
            appended.drain(..=end);
        }
        let mut lines = cursor.carry;
        lines.append(&mut appended);
        let last_end = lines.iter().rposition(|&byte| byte == NEWLINE);
        let carry = lines.split_off(last_end.map_or(0, |end| end + 1));
        let next = Cursor {
            carry,
            ..Cursor::at(byte_offset)
        };
        self.keep(path, next);
        Some(terminated_ids(&String::from_utf8_lossy(&lines)))
    }

    fn keep(&self, path: &str, cursor: Cursor) {
        let mut cursors = locked(&self.cursors);
        cursors.shift_remove(path);
        cursors.insert(path.to_owned(), cursor);
        if cursors.len() > CURSOR_LIMIT {
            cursors.shift_remove_index(0);
        }
    }
}
