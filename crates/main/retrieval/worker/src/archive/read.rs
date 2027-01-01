//! Reads an archived conversation back: its end for the viewer, and a page of what is before that.

use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
pub use kangentic_agent_core::transcripts::{ArchivedConversation, ArchivedPage};
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_shared_types::{TranscriptEntry, TranscriptPageDirection};
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use serde_json::Value;

use super::{as_bytes, as_stored, blocking, has_archive_tables, short_id};
use crate::error::WorkerError;
use crate::json;

const READ_CACHE_LIMIT: usize = 16;
const READ_CACHE_BYTE_BUDGET: u64 = 128 * 1024 * 1024;

/// The byte the first line of a row starts at. A row starts at the line end before it, but for the first one.
#[must_use]
pub const fn archive_row_line_start(row_start: u64) -> u64 {
    if row_start == 0 { 0 } else { row_start + 1 }
}

const fn archive_row_line_end(source_end: u64, total_bytes: u64) -> u64 {
    if source_end >= total_bytes {
        source_end
    } else {
        source_end + 1
    }
}

struct CachedRead {
    revision: i64,
    max_source_bytes: u64,
    /// How much of the source it was made from, which is what the cache counts.
    span: u64,
    conversation: Arc<ArchivedConversation>,
}

/// The database's file, and the conversation in it.
type CacheKey = (String, String);

fn cache_key(connection: &Connection, agent_session_id: &str) -> CacheKey {
    (
        connection.path().unwrap_or_default().to_owned(),
        agent_session_id.to_owned(),
    )
}

/// Reads the archive, and keeps what was read last until the archive changes. Clones share what they keep.
#[derive(Clone, Default)]
pub struct ArchiveReader {
    kept: Arc<Mutex<IndexMap<CacheKey, CachedRead>>>,
}

/// One row, whose content is split into pieces.
struct RowSpan {
    row_start: i64,
    source_end: i64,
    piece_count: i64,
}

impl RowSpan {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            row_start: row.get("rowStart")?,
            source_end: row.get("sourceEnd")?,
            piece_count: row.get("pieceCount")?,
        })
    }

    /// The compressed content. None when a piece is missing, as it is while the row is written.
    fn payload(
        &self,
        connection: &Connection,
        agent_session_id: &str,
    ) -> rusqlite::Result<Option<Vec<u8>>> {
        let mut statement = connection.prepare_cached(
            "SELECT payload FROM transcript_archive_rows WHERE agent_session_id = ? AND row_start = ? ORDER BY piece",
        )?;
        let pieces = statement.query_map(params![agent_session_id, self.row_start], |row| {
            row.get::<_, Vec<u8>>(0)
        })?;
        let pieces: Vec<Vec<u8>> = pieces.collect::<Result<_, _>>()?;
        Ok((as_stored(pieces.len() as u64) == self.piece_count).then(|| pieces.concat()))
    }
}

/// Why a row could not be read. It is left out then.
#[derive(Debug, thiserror::Error)]
enum UnreadableRow {
    #[error(transparent)]
    Compressed(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn row_entries(payload: &[u8]) -> Result<Vec<TranscriptEntry>, UnreadableRow> {
    let mut json = Vec::new();
    brotli::BrotliDecompress(&mut &payload[..], &mut json)?;
    let mut entries: Vec<TranscriptEntry> = json::parse(&String::from_utf8_lossy(&json))?;
    entries.retain(|entry| match entry {
        TranscriptEntry::Unknown(entry) => entry["kind"].is_string(),
        _ => true,
    });
    Ok(entries)
}

/// The entries of a row, read on a thread for such work. None when it cannot be read.
async fn read_row(agent_session_id: &str, payload: Vec<u8>) -> Option<Vec<TranscriptEntry>> {
    let read = blocking(move || row_entries(&payload)).await;
    let error = match read {
        Ok(Ok(entries)) => return Some(entries),
        Ok(Err(error)) => error.to_string(),
        Err(error) => error.to_string(),
    };
    let id = short_id(agent_session_id);
    tracing::warn!("[retrieval] an archived row of {id} could not be read: {error}");
    None
}

fn revision(connection: &Connection, agent_session_id: &str) -> rusqlite::Result<Option<i64>> {
    if !has_archive_tables(connection)? {
        return Ok(None);
    }
    connection
        .prepare_cached("SELECT revision FROM transcript_archive_state WHERE agent_session_id = ?")?
        .query_row([agent_session_id], |row| row.get(0))
        .optional()
}

/// `entry.origin?.position`
fn origin_position(entry: &TranscriptEntry) -> Option<f64> {
    match entry {
        TranscriptEntry::User { origin, .. }
        | TranscriptEntry::Assistant { origin, .. }
        | TranscriptEntry::ToolResult { origin, .. }
        | TranscriptEntry::System { origin, .. } => {
            origin.as_ref().map(|origin| origin.position.get())
        }
        TranscriptEntry::Unknown(entry) => {
            entry.pointer("/origin/position").and_then(Value::as_f64)
        }
    }
}

/// What a read of a conversation's end found before it waits.
enum Found {
    Kept(Arc<ArchivedConversation>),
    Rows {
        key: CacheKey,
        revision: i64,
        omitted: u64,
        total: u64,
        payloads: Vec<Vec<u8>>,
    },
}

impl ArchiveReader {
    fn kept<T>(&self, work: impl FnOnce(&mut IndexMap<CacheKey, CachedRead>) -> T) -> T {
        work(&mut self.kept.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn keep(&self, key: CacheKey, read: CachedRead) {
        let limits = BoundedLruOptions {
            limit: READ_CACHE_LIMIT,
            byte_budget: READ_CACHE_BYTE_BUDGET,
            size_of: |read: &CachedRead| read.span,
            min_retained: 1,
        };
        self.kept(|kept| touch_bounded(kept, key, read, &limits));
    }

    pub(super) fn forget(&self, connection: &Connection, agent_session_id: &str) {
        self.kept(|kept| kept.shift_remove(&cache_key(connection, agent_session_id)));
    }

    /// The end of the conversation: as many whole rows as `max_source_bytes` of the source hold, and one at least. None
    /// when the archive has nothing of it.
    ///
    /// The entries are the same allocation for as long as the archive has not changed.
    ///
    /// # Errors
    /// When the database does not answer.
    pub async fn conversation(
        &self,
        database: &impl IndexDatabase,
        agent_session_id: &str,
        max_source_bytes: u64,
    ) -> Result<Option<Arc<ArchivedConversation>>, WorkerError> {
        let found = database
            .with(|connection| self.find_end(connection, agent_session_id, max_source_bytes))?;
        let (key, revision, omitted, total, payloads) = match found {
            None => return Ok(None),
            Some(Found::Kept(conversation)) => return Ok(Some(conversation)),
            Some(Found::Rows {
                key,
                revision,
                omitted,
                total,
                payloads,
            }) => (key, revision, omitted, total, payloads),
        };
        let mut entries = Vec::new();
        for payload in payloads {
            entries.extend(
                read_row(agent_session_id, payload)
                    .await
                    .unwrap_or_default(),
            );
        }
        let conversation = Arc::new(ArchivedConversation {
            entries: Arc::new(entries),
            starts_at: archive_row_line_start(omitted),
            total_bytes: total,
        });
        let read = CachedRead {
            revision,
            max_source_bytes,
            span: total.saturating_sub(omitted),
            conversation: Arc::clone(&conversation),
        };
        self.keep(key, read);
        Ok(Some(conversation))
    }

    fn find_end(
        &self,
        connection: &Connection,
        agent_session_id: &str,
        max_source_bytes: u64,
    ) -> Result<Option<Found>, IndexError> {
        let Some(revision) = revision(connection, agent_session_id)? else {
            return Ok(None);
        };
        let key = cache_key(connection, agent_session_id);
        let is_current = |read: &CachedRead| {
            read.revision == revision && read.max_source_bytes == max_source_bytes
        };
        let kept = self.kept(|kept| {
            if !kept.get(&key).is_some_and(is_current) {
                return None;
            }
            // It becomes the newest one, so that it is dropped last.
            let read = kept.shift_remove(&key)?;
            let conversation = Arc::clone(&read.conversation);
            kept.insert(key.clone(), read);
            Some(conversation)
        });
        if let Some(conversation) = kept {
            return Ok(Some(Found::Kept(conversation)));
        }

        let mut statement = connection.prepare_cached(
            "SELECT row_start AS rowStart, MAX(source_end) AS sourceEnd, MAX(piece_count) AS pieceCount
             FROM transcript_archive_rows WHERE agent_session_id = ?
             GROUP BY row_start ORDER BY row_start DESC",
        )?;
        let rows = statement.query_map([agent_session_id], RowSpan::read)?;
        let rows: Vec<RowSpan> = rows.collect::<Result<_, _>>()?;
        let Some(newest) = rows.first() else {
            return Ok(None);
        };
        let mut span = 0;
        let mut omitted = 0;
        let mut payloads = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let row_span = as_bytes(row.source_end - row.row_start);
            if index > 0 && span + row_span > max_source_bytes {
                break;
            }
            span += row_span;
            omitted = as_bytes(row.row_start);
            payloads.extend(row.payload(connection, agent_session_id)?);
        }
        payloads.reverse();
        Ok(Some(Found::Rows {
            key,
            revision,
            omitted,
            total: as_bytes(newest.source_end),
            payloads,
        }))
    }
}

/// The row before, after or around a position of the conversation. None when there is none, or it cannot be read.
///
/// # Errors
/// When the database does not answer.
pub async fn read_archived_page(
    database: &impl IndexDatabase,
    agent_session_id: &str,
    direction: TranscriptPageDirection,
    position: u64,
) -> Result<Option<ArchivedPage>, WorkerError> {
    let found = database.with(|connection| {
        let Some(revision) = revision(connection, agent_session_id)? else {
            return Ok(None);
        };
        let total: Option<i64> = connection
            .prepare_cached(
                "SELECT MAX(source_end) AS total FROM transcript_archive_rows WHERE agent_session_id = ?",
            )?
            .query_row([agent_session_id], |row| row.get(0))?;
        let total = as_bytes(total.unwrap_or_default());
        if total == 0 {
            return Ok(None);
        }
        let Some(row) = page_row(connection, agent_session_id, direction, position)? else {
            return Ok(None);
        };
        let payload = row.payload(connection, agent_session_id)?;
        Ok(payload.map(|payload| (revision, total, row, payload)))
    })?;
    let Some((revision, total_position, row, payload)) = found else {
        return Ok(None);
    };
    let Some(mut entries) = read_row(agent_session_id, payload).await else {
        return Ok(None);
    };
    let row_start = as_bytes(row.row_start);
    let mut start_position = archive_row_line_start(row_start);
    let mut end_position = archive_row_line_end(as_bytes(row.source_end), total_position);
    match direction {
        TranscriptPageDirection::Before => end_position = end_position.min(position),
        TranscriptPageDirection::After => start_position = start_position.max(position),
        TranscriptPageDirection::Around => {}
    }
    #[expect(clippy::cast_precision_loss, reason = "no conversation is that long")]
    let page = start_position as f64..end_position as f64;
    entries.retain(|entry| origin_position(entry).is_none_or(|position| page.contains(&position)));
    Ok(Some(ArchivedPage {
        entries,
        revision,
        start_position,
        end_position,
        total_position,
        reached_start: row_start == 0,
    }))
}

fn page_row(
    connection: &Connection,
    agent_session_id: &str,
    direction: TranscriptPageDirection,
    position: u64,
) -> rusqlite::Result<Option<RowSpan>> {
    fn first(
        connection: &Connection,
        condition: &str,
        values: impl Params,
    ) -> rusqlite::Result<Option<RowSpan>> {
        let sql = format!(
            "SELECT row_start AS rowStart, MAX(source_end) AS sourceEnd, MAX(piece_count) AS pieceCount
             FROM transcript_archive_rows WHERE agent_session_id = ? GROUP BY row_start {condition} LIMIT 1"
        );
        connection
            .prepare_cached(&sql)?
            .query_row(values, RowSpan::read)
            .optional()
    }

    let values = params![agent_session_id, as_stored(position)];
    match direction {
        TranscriptPageDirection::Before => first(
            connection,
            "HAVING (CASE WHEN row_start = 0 THEN 0 ELSE row_start + 1 END) < ? ORDER BY row_start DESC",
            values,
        ),
        TranscriptPageDirection::After => first(
            connection,
            "HAVING MAX(source_end) >= ? ORDER BY row_start ASC",
            values,
        ),
        TranscriptPageDirection::Around => {
            let around = first(
                connection,
                "HAVING row_start <= ? ORDER BY row_start DESC",
                values,
            )?;
            if around.is_some() {
                return Ok(around);
            }
            first(connection, "ORDER BY row_start ASC", [agent_session_id])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A kind of entry that a newer version wrote still says where it stood.
    #[test]
    fn an_entry_of_an_unknown_kind_keeps_its_place() {
        let entry = TranscriptEntry::Unknown;
        let placed = entry(json!({ "kind": "later", "origin": { "position": 7 } }));
        assert_eq!(origin_position(&placed), Some(7.0));
        assert_eq!(origin_position(&entry(json!({ "kind": "later" }))), None);
    }
}
