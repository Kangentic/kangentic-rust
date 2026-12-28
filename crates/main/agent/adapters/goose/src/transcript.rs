//! The second half of `transcript-parser.ts`: a conversation out of Goose's database, whole or a page of it.
//!
//! A position is the number of bytes of all messages before one, by the size of their `content_json`.

use std::collections::HashMap;
use std::ops::Range;

use indexmap::IndexMap;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_types::{
    Number, TranscriptEntry, TranscriptPageUnavailableReason, TranscriptToolCounts, TranscriptUsage,
};
use rusqlite::Connection;

use super::messages::{
    GooseMessageRow, MapGooseRowsOptions, ToolCallTally, map_goose_rows, tally_tool_rows,
};
use super::session_store::{GooseSessionRow, GooseStore, find_goose_session};
use crate::paging::{Extents, MessageKey, TranscriptTail};
use crate::store::{TimeWindow, number_column, text_column};

/// The id of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowId(i64);

impl MessageKey for RowId {
    const END_CURSOR: &'static str = "g:end";

    fn cursor(&self) -> String {
        format!("g:{}", self.0)
    }

    fn from_cursor(cursor: &str) -> Option<Self> {
        let digits = cursor.strip_prefix("g:")?;
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok().map(Self)
    }
}

fn extents(database: &Connection, session_id: &str) -> rusqlite::Result<Extents<RowId>> {
    let mut statement = database.prepare(
        "SELECT id, octet_length(content_json) AS size FROM messages WHERE session_id = ? ORDER BY id ASC",
    )?;
    let sizes = statement.query_map([session_id], |row| {
        let size = row.get::<_, Option<i64>>(1)?.unwrap_or_default();
        Ok((RowId(row.get(0)?), u64::try_from(size).unwrap_or_default()))
    })?;
    let sizes: Vec<_> = sizes.collect::<rusqlite::Result<_>>()?;
    Ok(Extents::new(sizes))
}

fn read_rows(
    database: &Connection,
    session: &GooseSessionRow,
    conversation_id: &str,
    extents: &Extents<RowId>,
    range: Range<usize>,
) -> rusqlite::Result<Vec<TranscriptEntry>> {
    let extents = extents.in_range(range);
    let (Some(first), Some(last)) = (extents.first(), extents.last()) else {
        return Ok(Vec::new());
    };
    let positions: HashMap<i64, u64> = extents
        .iter()
        .map(|extent| (extent.key.0, extent.position))
        .collect();
    let mut statement = database.prepare(
        "SELECT * FROM messages WHERE session_id = ? AND id >= ? AND id <= ? ORDER BY id ASC",
    )?;
    let rows = statement.query_map((&session.id, first.key.0, last.key.0), |row| {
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

impl GooseStore {
    /// `readGooseTail(dbPath, sessionName)`: the newest messages that fit in `window_bytes`, behind a notice when
    /// something is left out. The app passes
    /// [`MAX_PARSE_SOURCE_BYTES`](kangentic_agent_launch::conversation::MAX_PARSE_SOURCE_BYTES).
    #[must_use]
    pub fn tail(&self, db_path: &str, session_name: &str, window_bytes: u64) -> TranscriptTail {
        self.with_database(db_path, TranscriptTail::default(), |database| {
            let Some(session) = find_goose_session(database, session_name)? else {
                return Ok(TranscriptTail::default());
            };
            let extents = extents(database, &session.id)?;
            extents.tail(session_name, window_bytes, |range| {
                read_rows(database, &session, session_name, &extents, range)
            })
        })
    }

    /// `readGooseTranscriptPage(dbPath, sessionName, request)`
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
        let unreadable =
            TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::ReadFailed);
        self.with_database(db_path, unreadable, |database| {
            let Some(session) = find_goose_session(database, session_name)? else {
                let reason = TranscriptPageUnavailableReason::NotFound;
                return Ok(TranscriptPageRead::Unavailable(reason));
            };
            let extents = extents(database, &session.id)?;
            extents.page(
                request,
                |first| format!("goose:{}:{}", session.id, first.0),
                |range| read_rows(database, &session, session_name, &extents, range),
            )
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

    fn tally(
        &self,
        db_path: &str,
        session_name: &str,
        window: TimeWindow,
    ) -> Option<ToolCallTally> {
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
