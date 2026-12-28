//! The half of `transcript-parser.ts` that reads the database: a conversation, whole or a part of it.
//!
//! A position is the number of characters of all messages before one, by the size of their records and their parts.

use std::collections::HashMap;
use std::ops::Range;

use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_domain::js::{decode_uri_component, encode_uri_component, is_digits};
use kangentic_shared_types::{
    Number, TranscriptEntry, TranscriptEntryOrigin, TranscriptPageUnavailableReason,
};
use rusqlite::{Connection, ToSql};

use super::history::OpenCodeStore;
use super::messages::{
    OpenCodeMessageRow, OpenCodePartRow, OpenCodeV2MessageRow, OpenCodeV2PartRow, OpenCodeV2Parts,
    group_open_code_v2_parts, map_open_code_remote_entries, map_open_code_rows,
    open_code_v2_row_entries,
};
use crate::paging::{Extents, MessageKey, TranscriptTail};
use crate::store::{number_column, text_column};

/// Which OpenCode's tables hold a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenCodeMessageStore {
    V1,
    V2,
}

/// What a query has when its table is not there, which is no failure: `isMissingTableError`.
pub(crate) fn or_without_table<T>(read: rusqlite::Result<T>, without: T) -> rusqlite::Result<T> {
    match read {
        Err(error) if says(&error, "no such table") => Ok(without),
        other => other,
    }
}

pub(crate) fn says(error: &rusqlite::Error, words: &str) -> bool {
    error.to_string().to_ascii_lowercase().contains(words)
}

/// `storeOf(database, sessionId)`: the one with the newest message, and OpenCode 1's for two of the same time.
///
/// # Errors
/// What `SQLite` says about the read.
pub fn open_code_message_store(
    database: &Connection,
    session_id: &str,
) -> rusqlite::Result<OpenCodeMessageStore> {
    let newest = |table: &str| {
        let sql = format!("SELECT MAX(time_created) AS newest FROM {table} WHERE session_id = ?");
        let newest = database.query_row(&sql, [session_id], |row| number_column(row, "newest"));
        or_without_table(newest, None)
    };
    let v1 = newest("message")?;
    let v2 = newest("session_message")?;
    Ok(match (v1, v2) {
        (None, Some(_)) => OpenCodeMessageStore::V2,
        (Some(v1), Some(v2)) if v2 > v1 => OpenCodeMessageStore::V2,
        _ => OpenCodeMessageStore::V1,
    })
}

/// A message's place in its table's order, and its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MessageBound {
    order: i64,
    id: String,
}

impl MessageKey for MessageBound {
    const END_CURSOR: &'static str = "o:end";

    fn cursor(&self) -> String {
        format!("o:{}:{}", self.order, encode_uri_component(&self.id))
    }

    fn from_cursor(cursor: &str) -> Option<Self> {
        let (order, id) = cursor.strip_prefix("o:")?.split_once(':')?;
        if !is_digits(order.strip_prefix('-').unwrap_or(order)) {
            return None;
        }
        Some(Self {
            order: order.parse().ok()?,
            id: decode_uri_component(id)?,
        })
    }
}

fn size_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<u64> {
    let size: Option<i64> = row.get("size")?;
    Ok(size.and_then(|size| u64::try_from(size).ok()).unwrap_or(0))
}

fn message_extents(
    database: &Connection,
    session_id: &str,
    store: OpenCodeMessageStore,
) -> rusqlite::Result<Extents<MessageBound>> {
    let (messages, parts, order) = match store {
        OpenCodeMessageStore::V1 => ("message", "part", "time_created"),
        OpenCodeMessageStore::V2 => ("session_message", "session_part", "seq"),
    };
    let part_sizes = || -> rusqlite::Result<HashMap<String, u64>> {
        let mut statement = database.prepare(&format!(
            "SELECT message_id AS messageId, SUM(length(data)) AS size FROM {parts} WHERE session_id = ? GROUP BY message_id"
        ))?;
        let sizes = statement.query_map([session_id], |row| {
            Ok((row.get("messageId")?, size_of(row)?))
        })?;
        sizes.collect()
    };
    let part_sizes = match store {
        OpenCodeMessageStore::V1 => part_sizes()?,
        // OpenCode has this table since 2.4.
        OpenCodeMessageStore::V2 => or_without_table(part_sizes(), HashMap::new())?,
    };
    let mut statement = database.prepare(&format!(
        "SELECT id, {order} AS \"order\", length(data) AS size FROM {messages} WHERE session_id = ? ORDER BY {order} ASC, id ASC"
    ))?;
    let sizes = statement.query_map([session_id], |row| {
        let id: String = row.get("id")?;
        let size = size_of(row)? + part_sizes.get(&id).copied().unwrap_or(0);
        let order = row.get("order")?;
        Ok((MessageBound { order, id }, size))
    })?;
    let sizes: Vec<_> = sizes.collect::<rusqlite::Result<_>>()?;
    Ok(Extents::new(sizes))
}

/// `readV2PartRows(database, sessionId, range)`: the parts of the messages in the range, or all of them.
pub(crate) fn v2_part_rows(
    database: &Connection,
    session_id: &str,
    range: Option<(&MessageBound, &MessageBound)>,
) -> rusqlite::Result<OpenCodeV2Parts> {
    let read = || {
        let in_range = "AND message_id IN (SELECT id FROM session_message WHERE session_id = ? AND (seq, id) >= (?, ?) AND (seq, id) <= (?, ?))";
        let mut statement = database.prepare(&format!(
            "SELECT message_id, ordinal, type, data FROM session_part WHERE session_id = ? {} ORDER BY message_id ASC, ordinal ASC",
            if range.is_some() { in_range } else { "" }
        ))?;
        let mut values: Vec<&dyn ToSql> = vec![&session_id];
        if let Some((first, last)) = &range {
            values.extend([
                &session_id as &dyn ToSql,
                &first.order,
                &first.id,
                &last.order,
                &last.id,
            ]);
        }
        let rows = statement.query_map(&*values, |row| {
            Ok(OpenCodeV2PartRow {
                message_id: row.get("message_id")?,
                ordinal: number_column(row, "ordinal")?.unwrap_or_default(),
                kind: text_column(row, "type")?.unwrap_or_default(),
                data: text_column(row, "data")?.unwrap_or_default(),
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    };
    or_without_table(read(), Vec::new()).map(group_open_code_v2_parts)
}

fn read_v2_messages(
    database: &Connection,
    session_id: &str,
    first: &MessageBound,
    last: &MessageBound,
) -> rusqlite::Result<Vec<TranscriptEntry>> {
    let mut statement = database.prepare(
        "SELECT id, type, time_created, data FROM session_message
         WHERE session_id = ? AND (seq, id) >= (?, ?) AND (seq, id) <= (?, ?)
         ORDER BY seq ASC, id ASC",
    )?;
    let bounds = (session_id, first.order, &first.id, last.order, &last.id);
    let rows = statement.query_map(bounds, |row| {
        Ok(OpenCodeV2MessageRow {
            id: row.get("id")?,
            kind: text_column(row, "type")?.unwrap_or_default(),
            time_created: number_column(row, "time_created")?.unwrap_or_default(),
            data: text_column(row, "data")?.unwrap_or_default(),
        })
    })?;
    let rows: Vec<OpenCodeV2MessageRow> = rows.collect::<rusqlite::Result<_>>()?;
    let parts = v2_part_rows(database, session_id, Some((first, last)))?;
    // Every row has its time, so no entry needs the present one.
    Ok(map_open_code_remote_entries(
        &open_code_v2_row_entries(&rows, &parts),
        Number::ZERO,
    ))
}

fn read_v1_messages(
    database: &Connection,
    session_id: &str,
    first: &MessageBound,
    last: &MessageBound,
) -> rusqlite::Result<Vec<TranscriptEntry>> {
    const RANGE: &str = "(time_created, id) >= (?, ?) AND (time_created, id) <= (?, ?)";
    let mut messages = database.prepare(&format!(
        "SELECT id, time_created, data FROM message WHERE session_id = ? AND {RANGE} ORDER BY time_created ASC, id ASC"
    ))?;
    let bounds = (session_id, first.order, &first.id, last.order, &last.id);
    let messages = messages.query_map(bounds, |row| {
        Ok(OpenCodeMessageRow {
            id: row.get("id")?,
            time_created: number_column(row, "time_created")?.unwrap_or_default(),
            data: text_column(row, "data")?.unwrap_or_default(),
        })
    })?;
    let messages: Vec<OpenCodeMessageRow> = messages.collect::<rusqlite::Result<_>>()?;
    let mut parts = database.prepare(&format!(
        "SELECT message_id, data FROM part WHERE session_id = ? AND message_id IN (
           SELECT id FROM message WHERE session_id = ? AND {RANGE}
         ) ORDER BY time_created ASC, id ASC"
    ))?;
    let bounds = (
        session_id,
        session_id,
        first.order,
        &first.id,
        last.order,
        &last.id,
    );
    let parts = parts.query_map(bounds, |row| {
        Ok(OpenCodePartRow {
            message_id: row.get("message_id")?,
            data: text_column(row, "data")?.unwrap_or_default(),
        })
    })?;
    let parts: Vec<OpenCodePartRow> = parts.collect::<rusqlite::Result<_>>()?;
    Ok(map_open_code_rows(&messages, &parts))
}

/// A session's messages, found without reading them.
struct Conversation<'a> {
    database: &'a Connection,
    session_id: &'a str,
    store: OpenCodeMessageStore,
    extents: Extents<MessageBound>,
}

impl<'a> Conversation<'a> {
    fn find(database: &'a Connection, session_id: &'a str) -> rusqlite::Result<Self> {
        let store = open_code_message_store(database, session_id)?;
        let extents = message_extents(database, session_id, store)?;
        Ok(Self {
            database,
            session_id,
            store,
            extents,
        })
    }

    /// `readMessages(...)`: each entry says where its message is.
    fn read(&self, range: Range<usize>) -> rusqlite::Result<Vec<TranscriptEntry>> {
        let extents = self.extents.in_range(range);
        let (Some(first), Some(last)) = (extents.first(), extents.last()) else {
            return Ok(Vec::new());
        };
        let read = match self.store {
            OpenCodeMessageStore::V1 => read_v1_messages,
            OpenCodeMessageStore::V2 => read_v2_messages,
        };
        let mut entries = read(self.database, self.session_id, &first.key, &last.key)?;
        let positions: HashMap<&str, u64> = extents
            .iter()
            .map(|extent| (extent.key.id.as_str(), extent.position))
            .collect();
        for entry in &mut entries {
            let (TranscriptEntry::User { uuid, origin, .. }
            | TranscriptEntry::Assistant { uuid, origin, .. }
            | TranscriptEntry::ToolResult { uuid, origin, .. }) = entry
            else {
                continue;
            };
            *origin = positions
                .get(uuid.as_str())
                .map(|position| TranscriptEntryOrigin {
                    conversation_id: self.session_id.to_owned(),
                    position: Number::from(*position),
                });
        }
        Ok(entries)
    }
}

/// The whole messages from a position on, as many as fit: `readOpenCodeTranscriptWindowAtPath`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenCodeTranscriptWindow {
    pub entries: Vec<TranscriptEntry>,
    pub next_byte_offset: u64,
    pub total_bytes: u64,
    pub first_byte_offset: u64,
    pub end_byte: u64,
}

impl OpenCodeStore {
    /// `withDatabase(dbPath, fallback, read)`. It blocks.
    pub fn with_database<T: Clone>(
        &self,
        db_path: &str,
        fallback: T,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> T {
        self.access
            .timed("transcript:read-opencode", fallback.clone(), || {
                self.read(db_path, read).unwrap_or(fallback)
            })
    }

    /// `readOpenCodeTailAtPath(dbPath, sessionId)`: the newest messages that fit in `window`, behind a notice when
    /// something is left out. The app passes
    /// [`MAX_PARSE_SOURCE_BYTES`](kangentic_agent_launch::conversation::MAX_PARSE_SOURCE_BYTES).
    #[must_use]
    pub fn tail(&self, db_path: &str, session_id: &str, window: u64) -> TranscriptTail {
        self.with_database(db_path, TranscriptTail::default(), |database| {
            let conversation = Conversation::find(database, session_id)?;
            conversation
                .extents
                .tail(session_id, window, |range| conversation.read(range))
        })
    }

    /// `readOpenCodeTranscriptWindowAtPath(dbPath, sessionId, startByte, maxBytes)`
    #[must_use]
    pub fn window(
        &self,
        db_path: &str,
        session_id: &str,
        start_byte: u64,
        max_bytes: u64,
    ) -> OpenCodeTranscriptWindow {
        let empty_at = |offset, total_bytes| OpenCodeTranscriptWindow {
            entries: Vec::new(),
            next_byte_offset: offset,
            total_bytes,
            first_byte_offset: offset,
            end_byte: offset,
        };
        self.with_database(db_path, empty_at(start_byte, 0), |database| {
            let conversation = Conversation::find(database, session_id)?;
            let extents = &conversation.extents;
            if extents.len() == 0 {
                return Ok(empty_at(start_byte, 0));
            }
            let total_bytes = extents.total();
            let from = extents.index_from(start_byte);
            if from == extents.len() {
                return Ok(empty_at(total_bytes, total_bytes));
            }
            let mut to = from + 1;
            while to < extents.len() && extents.span(from, to + 1) <= max_bytes {
                to += 1;
            }
            let end_byte = extents.start_of(to);
            Ok(OpenCodeTranscriptWindow {
                entries: conversation.read(from..to)?,
                next_byte_offset: end_byte,
                total_bytes,
                first_byte_offset: extents.start_of(from),
                end_byte,
            })
        })
    }

    /// `readOpenCodeTranscriptPage(dbPath, sessionId, request)`
    #[must_use]
    pub fn page(
        &self,
        db_path: &str,
        session_id: &str,
        request: &TranscriptPageReadRequest,
    ) -> TranscriptPageRead {
        if !self.access.files.exists(db_path) {
            return TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing);
        }
        let unreadable =
            TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::ReadFailed);
        self.with_database(db_path, unreadable, |database| {
            let conversation = Conversation::find(database, session_id)?;
            conversation.extents.page(
                request,
                |first| format!("opencode:{}", first.id),
                |range| conversation.read(range),
            )
        })
    }
}
