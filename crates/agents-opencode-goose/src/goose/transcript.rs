//! The second half of `transcript-parser.ts`: a conversation out of Goose's database, whole or a page of it.
//!
//! A position is the number of bytes of all messages before one, by the size of their `content_json`.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_agent_launch::conversation::{
    TranscriptPage, TranscriptPageRead, TranscriptPageReadRequest, TruncatedHistory,
    prepend_truncation_marker,
};
use kangentic_shared_types::{
    Number, TranscriptEntry, TranscriptPageDirection, TranscriptPageUnavailableReason, TranscriptToolCounts,
    TranscriptUsage,
};
use rusqlite::Connection;

use super::messages::{
    GooseMessageRow, MapGooseRowsOptions, TimeWindow, ToolCallTally, map_goose_rows, tally_tool_rows,
};
use super::session_store::{GooseSessionRow, GooseStore, find_goose_session};
use crate::store::{number_column, text_column};

const END_CURSOR: &str = "g:end";

/// One message's place in the conversation.
#[derive(Debug, Clone, Copy)]
struct MessageExtent {
    id: i64,
    size: u64,
    position: u64,
}

/// Every message's place, without reading a message.
struct Extents(Vec<MessageExtent>);

impl Extents {
    fn read(database: &Connection, session_id: &str) -> rusqlite::Result<Self> {
        let mut statement = database.prepare(
            "SELECT id, octet_length(content_json) AS size FROM messages WHERE session_id = ? ORDER BY id ASC",
        )?;
        let sizes = statement.query_map([session_id], |row| {
            let size = row.get::<_, Option<i64>>(1)?.unwrap_or_default();
            Ok((row.get(0)?, u64::try_from(size).unwrap_or_default()))
        })?;
        let mut position = 0;
        let extents = sizes.map(|size| {
            let (id, size) = size?;
            let extent = MessageExtent { id, size, position };
            position += size;
            Ok(extent)
        });
        extents.collect::<rusqlite::Result<_>>().map(Self)
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    /// Where the message at `index` starts, or where the conversation ends.
    fn start_of(&self, index: usize) -> u64 {
        self.0
            .get(index)
            .map_or_else(|| self.total(), |extent| extent.position)
    }

    fn total(&self) -> u64 {
        self.0.last().map_or(0, |last| last.position + last.size)
    }

    fn cursor(&self, index: usize) -> String {
        let extent = self.0.get(index);
        extent.map_or_else(|| END_CURSOR.to_owned(), |extent| format!("g:{}", extent.id))
    }

    fn index_of_cursor(&self, cursor: Option<&str>) -> Option<usize> {
        let cursor = cursor?;
        if cursor == END_CURSOR {
            return Some(self.len());
        }
        let digits = cursor.strip_prefix("g:")?;
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let id: i64 = digits.parse().ok()?;
        self.0.iter().position(|extent| extent.id == id)
    }

    /// The bytes of the messages from `start` up to `end`.
    fn span(&self, start: usize, end: usize) -> u64 {
        if end > start {
            self.start_of(end) - self.start_of(start)
        } else {
            0
        }
    }
}

fn read_rows(
    database: &Connection,
    session: &GooseSessionRow,
    conversation_id: &str,
    extents: &Extents,
    range: std::ops::Range<usize>,
) -> rusqlite::Result<Vec<TranscriptEntry>> {
    let extents = extents.0.get(range).unwrap_or_default();
    let (Some(first), Some(last)) = (extents.first(), extents.last()) else {
        return Ok(Vec::new());
    };
    let positions: HashMap<i64, u64> = extents
        .iter()
        .map(|extent| (extent.id, extent.position))
        .collect();
    let mut statement = database
        .prepare("SELECT * FROM messages WHERE session_id = ? AND id >= ? AND id <= ? ORDER BY id ASC")?;
    let rows = statement.query_map((&session.id, first.id, last.id), |row| {
        Ok(GooseMessageRow {
            id: row.get("id")?,
            role: text_column(row, "role")?.unwrap_or_default(),
            content_json: text_column(row, "content_json")?.unwrap_or_default(),
            created_timestamp: number_column(row, "created_timestamp")?.unwrap_or_default(),
            metadata_json: text_column(row, "metadata_json")?,
        })
    })?;
    let rows: Vec<GooseMessageRow> = rows.collect::<rusqlite::Result<_>>()?;
    let options = MapGooseRowsOptions {
        model: session.model_name.as_deref(),
        origin: Some((conversation_id, &positions)),
    };
    Ok(map_goose_rows(&rows, &options))
}

/// The end of a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GooseTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub total_position: u64,
}

impl GooseStore {
    /// `readGooseTail(dbPath, sessionName)`: the newest messages that fit in `window_bytes`, behind a notice when
    /// something is left out. The app passes
    /// [`MAX_PARSE_SOURCE_BYTES`](kangentic_agent_launch::conversation::MAX_PARSE_SOURCE_BYTES).
    #[must_use]
    pub fn tail(&self, db_path: &str, session_name: &str, window_bytes: u64) -> GooseTranscript {
        self.with_database(db_path, GooseTranscript::default(), |database| {
            let Some(session) = find_goose_session(database, session_name)? else {
                return Ok(GooseTranscript::default());
            };
            let extents = Extents::read(database, &session.id)?;
            let end = extents.len();
            if end == 0 {
                return Ok(GooseTranscript::default());
            }
            let mut start = end - 1;
            while start > 0 && extents.span(start - 1, end) <= window_bytes {
                start -= 1;
            }
            let entries = read_rows(database, &session, session_name, &extents, start..end)?;
            let history = TruncatedHistory {
                conversation_id: session_name.to_owned(),
                cursor: extents.cursor(start),
            };
            let total_position = extents.total();
            Ok(GooseTranscript {
                entries: prepend_truncation_marker(
                    entries,
                    extents.start_of(start),
                    total_position,
                    Some(&history),
                ),
                total_position,
            })
        })
    }

    /// `readGooseTranscriptPage(dbPath, sessionName, request)`. A message larger than the page is a page of its own.
    #[must_use]
    pub fn page(
        &self,
        db_path: &str,
        session_name: &str,
        request: &TranscriptPageReadRequest,
    ) -> TranscriptPageRead {
        if !self.access.files.exists(db_path) {
            return TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing);
        }
        let unreadable = TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::ReadFailed);
        self.with_database(db_path, unreadable, |database| {
            read_page(database, session_name, request)
        })
    }

    /// `readGooseTranscriptUsage(dbPath, sessionName)`: the tokens of the session's whole life.
    #[must_use]
    pub fn transcript_usage(&self, db_path: &str, session_name: &str) -> Option<TranscriptUsage> {
        let session = self.session(db_path, session_name)?;
        let input_tokens = session.accumulated_input_tokens.or(session.input_tokens);
        let output_tokens = session.accumulated_output_tokens.or(session.output_tokens);
        (input_tokens.is_some() || output_tokens.is_some()).then(|| TranscriptUsage {
            input_tokens: input_tokens.unwrap_or_default(),
            output_tokens: output_tokens.unwrap_or_default(),
        })
    }

    fn tally(&self, db_path: &str, session_name: &str, window: TimeWindow) -> Option<ToolCallTally> {
        self.with_database(db_path, None, |database| {
            let Some(session) = find_goose_session(database, session_name)? else {
                return Ok(None);
            };
            let mut statement = database.prepare(
                "SELECT content_json, created_timestamp FROM messages WHERE session_id = ? AND (content_json LIKE '%\"toolRequest\"%' OR content_json LIKE '%\"toolResponse\"%') ORDER BY id ASC",
            )?;
            let rows = statement.query_map([&session.id], |row| {
                let content = text_column(row, "content_json")?.unwrap_or_default();
                Ok((content, number_column(row, "created_timestamp")?.unwrap_or_default()))
            })?;
            let rows: Vec<(String, Number)> = rows.collect::<rusqlite::Result<_>>()?;
            let rows = rows.iter().map(|(content, created)| (content.as_str(), *created));
            Ok(Some(tally_tool_rows(rows, window)))
        })
    }

    /// `readGooseToolCounts(dbPath, sessionName, sinceMs, untilMs)`
    #[must_use]
    pub fn tool_counts(
        &self,
        db_path: &str,
        session_name: &str,
        window: TimeWindow,
    ) -> Option<TranscriptToolCounts> {
        self.tally(db_path, session_name, window)?.counts()
    }

    /// `readGooseToolResultTokens(dbPath, sessionName, sinceMs, untilMs)`
    #[must_use]
    pub fn tool_result_tokens(
        &self,
        db_path: &str,
        session_name: &str,
        window: TimeWindow,
    ) -> Option<IndexMap<String, Number>> {
        let tally = self.tally(db_path, session_name, window)?;
        Some(tally.result_tokens_by_tool)
    }
}

fn read_page(
    database: &Connection,
    session_name: &str,
    request: &TranscriptPageReadRequest,
) -> rusqlite::Result<TranscriptPageRead> {
    let not_found = TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::NotFound);
    let Some(session) = find_goose_session(database, session_name)? else {
        return Ok(not_found);
    };
    let extents = Extents::read(database, &session.id)?;
    let Some(first) = extents.0.first() else {
        return Ok(not_found);
    };
    let source_token = format!("goose:{}:{}", session.id, first.id);
    let asked_token = request.source_token.as_deref().filter(|token| !token.is_empty());
    if asked_token.is_some_and(|asked| asked != source_token) {
        return Ok(TranscriptPageRead::Reset);
    }
    let until = request.until_position.unwrap_or_else(|| extents.total());
    let until_index = extents.0.iter().position(|extent| extent.position >= until);
    let until_index = until_index.unwrap_or(extents.len());
    let Some((from, to)) = page_range(&extents, request, until_index) else {
        return Ok(TranscriptPageRead::Reset);
    };
    Ok(TranscriptPageRead::Page(TranscriptPage {
        source_token,
        start_cursor: extents.cursor(from),
        end_cursor: extents.cursor(to),
        start_position: extents.start_of(from),
        end_position: extents.start_of(to),
        total_position: extents.total(),
        reached_start: from == 0,
        reached_end: to >= until_index,
        entries: read_rows(database, &session, session_name, &extents, from..to)?,
    }))
}

/// The messages of the page. `None` for a cursor the session does not have.
fn page_range(
    extents: &Extents,
    request: &TranscriptPageReadRequest,
    until_index: usize,
) -> Option<(usize, usize)> {
    let max_bytes = request.max_bytes.max(1);
    let fits = |from, to| extents.span(from, to) <= max_bytes;
    let cursor = || extents.index_of_cursor(request.cursor.as_deref());
    match request.direction {
        TranscriptPageDirection::Before => {
            let to = cursor()?;
            let mut from = to;
            while from > 0 && (from == to || fits(from - 1, to)) {
                from -= 1;
            }
            Some((from, to))
        }
        TranscriptPageDirection::After => {
            let from = cursor()?;
            let mut to = from;
            while to < until_index && (to == from || fits(from, to + 1)) {
                to += 1;
            }
            Some((from, to))
        }
        TranscriptPageDirection::Around => {
            let target = request.position.unwrap_or_default();
            let mut from = extents
                .0
                .iter()
                .position(|extent| extent.position + extent.size > target)
                .filter(|center| *center < until_index)
                .unwrap_or_else(|| until_index.saturating_sub(1));
            let mut to = (from + 1).min(until_index);
            loop {
                let before = (from, to);
                if from > 0 && fits(from - 1, to) {
                    from -= 1;
                }
                if to < until_index && fits(from, to + 1) {
                    to += 1;
                }
                if before == (from, to) {
                    return Some((from, to));
                }
            }
        }
    }
}
