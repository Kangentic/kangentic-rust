//! What a session printed to its terminal, as plain text (`transcript-repository.ts`). It is kept whole, and
//! stays when its session's row goes.
//!
//! Each flush is a row of `session_transcript_chunks`. An older transcript is one text in
//! `session_transcripts`, and is read as the oldest part until the search worker has cut it into rows with a
//! negative `seq`.

use kangentic_database::Stamps;
use kangentic_shared_types::Number;
use rusqlite::{Connection, params, params_from_iter};
use serde::Serialize;

use crate::error::Result;
use crate::js::tail;
use crate::sql::{Places, Row, at, column, column_of_all, first, run};
use kangentic_shared_domain::js::length;

/// The end of a transcript, and how large all of it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTail {
    pub tail: String,
    pub full_length: Number,
    pub size_bytes: Number,
    pub created_at: String,
    pub updated_at: String,
}

/// The transcript's row in the older table, without its text.
struct Legacy {
    chars: Number,
    size_bytes: Number,
    created_at: String,
    updated_at: String,
}

impl Legacy {
    fn times(&self) -> [&str; 2] {
        [&self.created_at, &self.updated_at]
    }
}

/// What a session's pieces add up to.
struct Totals {
    pieces: Number,
    chars: Number,
    bytes: Number,
    first_at: Option<String>,
    last_at: Option<String>,
}

pub struct TranscriptRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> TranscriptRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Adds a piece at the end of a session's transcript.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn append_chunk(&self, session_id: &str, chunk: &str) -> Result<()> {
        run(
            self.connection,
            "INSERT INTO session_transcript_chunks (session_id, seq, chars, bytes, created_at, text)
             VALUES (?, (SELECT MAX(COALESCE(MAX(seq), -1), -1) + 1 FROM session_transcript_chunks WHERE session_id = ?), ?, ?, ?, ?)",
            params![
                session_id,
                session_id,
                Number::from(length(chunk)).get(),
                Number::from(chunk.len()).get(),
                self.stamps.now(),
                chunk
            ],
        )?;
        Ok(())
    }

    /// The whole transcript.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_transcript_text(&self, session_id: &str) -> Result<Option<String>> {
        // The text and its times in one read: the search worker deletes the row on a connection of its own.
        let sql = "SELECT transcript, created_at, updated_at FROM session_transcripts WHERE session_id = ?";
        let oldest: Option<[String; 3]> = first(self.connection, sql, [session_id], |row| {
            Ok([at(row, 0)?, at(row, 1)?, at(row, 2)?])
        })?;
        let times = oldest
            .as_ref()
            .map(|[_, created_at, updated_at]| [created_at.as_str(), updated_at.as_str()]);
        let (condition, values) = pieces_of(session_id, times);
        let sql =
            format!("SELECT text FROM session_transcript_chunks WHERE {condition} ORDER BY seq");
        let pieces: Vec<String> = column_of_all(self.connection, &sql, params_from_iter(values))?;
        if oldest.is_none() && pieces.is_empty() {
            return Ok(None);
        }
        let oldest = oldest.map(|[text, ..]| text).unwrap_or_default();
        Ok(Some(oldest + &pieces.concat()))
    }

    /// The last `max_chars` UTF-16 units of a transcript, without reading the rest.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_transcript_tail(
        &self,
        session_id: &str,
        max_chars: usize,
    ) -> Result<Option<TranscriptTail>> {
        let legacy = self.legacy(session_id)?;
        let (condition, values) = pieces_of(session_id, legacy.as_ref().map(Legacy::times));
        let sql = format!(
            "SELECT COUNT(*) AS pieces, COALESCE(SUM(chars), 0) AS chars, COALESCE(SUM(bytes), 0) AS bytes,
                    MIN(created_at) AS first_at, MAX(created_at) AS last_at
             FROM session_transcript_chunks WHERE {condition}"
        );
        let totals = first(self.connection, &sql, params_from_iter(&values), |row| {
            Ok(Totals {
                pieces: column(row, "pieces")?,
                chars: column(row, "chars")?,
                bytes: column(row, "bytes")?,
                first_at: column(row, "first_at")?,
                last_at: column(row, "last_at")?,
            })
        })?;
        // The sums always give one row, so only an empty transcript ends here.
        let Some(totals) = totals.filter(|totals| totals.pieces > Number::ZERO || legacy.is_some())
        else {
            return Ok(None);
        };

        let (mut text, collected) = self.newest_pieces(condition, &values, max_chars)?;
        if collected < max_chars
            && legacy
                .as_ref()
                .is_some_and(|legacy| legacy.chars > Number::ZERO)
        {
            // KEPT BUG: SQLite counts characters where the newer table counts UTF-16 units, so this can be longer
            // than what is missing, and `full_length` adds the two.
            let missing = Number::from(max_chars - collected).get();
            let sql = "SELECT substr(transcript, ?) FROM session_transcripts WHERE session_id = ?";
            let older: Option<String> =
                first(self.connection, sql, params![-missing, session_id], |row| {
                    at(row, 0)
                })?;
            text.insert_str(0, &older.unwrap_or_default());
        }
        let mut answer = TranscriptTail {
            tail: tail(&text, max_chars),
            full_length: totals.chars,
            size_bytes: totals.bytes,
            created_at: totals.first_at.unwrap_or_default(),
            updated_at: totals.last_at.clone().unwrap_or_default(),
        };
        if let Some(legacy) = legacy {
            answer.full_length += legacy.chars;
            answer.size_bytes += legacy.size_bytes;
            answer.created_at = legacy.created_at;
            answer.updated_at = totals.last_at.unwrap_or(legacy.updated_at);
        }
        Ok(Some(answer))
    }

    /// How many bytes a transcript takes. 0 when there is none.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_size_bytes(&self, session_id: &str) -> Result<Number> {
        let legacy = self.legacy(session_id)?;
        let (condition, values) = pieces_of(session_id, legacy.as_ref().map(Legacy::times));
        let sql = format!(
            "SELECT COALESCE(SUM(bytes), 0) FROM session_transcript_chunks WHERE {condition}"
        );
        let pieces: Option<Number> =
            first(self.connection, &sql, params_from_iter(values), |row| {
                at(row, 0)
            })?;
        let older = legacy.map_or(Number::ZERO, |legacy| legacy.size_bytes);
        Ok(pieces.unwrap_or(Number::ZERO) + older)
    }

    /// The newest pieces that together have at least `max_chars` units, and how many units they have.
    fn newest_pieces(
        &self,
        condition: &str,
        values: &[&str],
        max_chars: usize,
    ) -> Result<(String, usize)> {
        let sql = format!(
            "SELECT text FROM session_transcript_chunks WHERE {condition} ORDER BY seq DESC"
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut newest_first: Vec<String> = Vec::new();
        let mut collected = 0;
        while collected < max_chars
            && let Some(row) = rows.next()?
        {
            let text: String = at(&Row::new(row, &Places::default()), 0)?;
            collected += length(&text);
            newest_first.push(text);
        }
        newest_first.reverse();
        Ok((newest_first.concat(), collected))
    }

    fn legacy(&self, session_id: &str) -> Result<Option<Legacy>> {
        let sql = "SELECT length(transcript) AS chars, size_bytes, created_at, updated_at FROM session_transcripts WHERE session_id = ?";
        Ok(first(self.connection, sql, [session_id], |row| {
            Ok(Legacy {
                chars: column(row, "chars")?,
                size_bytes: column(row, "size_bytes")?,
                created_at: column(row, "created_at")?,
                updated_at: column(row, "updated_at")?,
            })
        })?)
    }
}

/// The condition for a session's pieces, with its values. While the older row is there, the pieces already cut
/// from it are left out: they have a negative `seq` and one of its two times.
fn pieces_of<'a>(
    session_id: &'a str,
    legacy_times: Option<[&'a str; 2]>,
) -> (&'static str, Vec<&'a str>) {
    match legacy_times {
        None => ("session_id = ?", vec![session_id]),
        Some([created_at, updated_at]) => (
            "session_id = ? AND NOT (seq < 0 AND created_at IN (?, ?))",
            vec![session_id, created_at, updated_at],
        ),
    }
}
