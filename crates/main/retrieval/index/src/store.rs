//! What the index has stored of a project (`retrieval-store.ts`).
//!
//! A [`RetrievalStore`] borrows the connection for one piece of work. What waits in between, such as a purge
//! that lets others write after each page, is a function that takes an [`IndexDatabase`] and gets the
//! connection anew each time.
//!
//! [`IndexDatabase`]: crate::store::connection::IndexDatabase

pub mod checkpoint_driver;
pub mod connection;
mod counts;
mod in_turns;
pub mod index_builds;
pub mod index_counts;
mod purge;
mod search;
mod sums;
pub mod timed_slices;
pub mod vec;
mod vectors;
pub mod write_budget;

use std::cell::RefCell;
use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_config::databases::table_exists;
use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::Number;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};

pub use counts::*;
pub use in_turns::*;
pub use purge::*;
pub use search::*;
pub use sums::*;
pub use vectors::*;

use crate::search::corpora::{COMMAND_TERMINAL_CORPUS, INDEX_CORPORA, IndexCorpus};
use crate::store::connection::IndexError;
use crate::store::vec::has_vec_support;
use crate::types::{ChunkInput, CorpusDocumentRef, IndexStateRow, StoredChunk};

/// The most pieces one transaction inserts.
pub const CHUNKS_PER_TRANSACTION: usize = 16;
/// The most pieces one transaction deletes.
pub const DELETES_PER_TRANSACTION: usize = 64;

/// The index in one project's database.
#[derive(Debug)]
pub struct RetrievalStore<'connection> {
    connection: &'connection Connection,
    /// The corpora with a table of vectors that this connection can open.
    vec_tables: RefCell<Vec<IndexCorpus>>,
}

/// What an index run changed of one document.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertedDocument {
    pub inserted_ids: Vec<i64>,
    pub deleted_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentKey {
    pub corpus: String,
    pub doc_id: String,
}

/// One piece's text and whose it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkTextRow {
    pub seq: i64,
    pub text: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub ts_end: Option<Number>,
}

/// A commit, and the text the index has of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitRecord {
    pub sha: String,
    pub text: String,
    pub committed_ms: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundCommit {
    #[serde(flatten)]
    pub commit: CommitRecord,
    pub task_id: Option<String>,
}

/// Where a document came from when it was indexed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSignature {
    pub source_path: Option<String>,
    pub source_mtime_ms: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStateStatus {
    pub corpus: String,
    pub doc_id: String,
    pub status: String,
}

struct ExistingChunk {
    id: i64,
    seq: i64,
    content_hash: String,
    turn_uuid_start: Option<String>,
    turn_uuid_end: Option<String>,
    session_id: Option<String>,
    task_id: Option<String>,
}

/// A column with a number, which `SQLite` may have stored whole or with a fraction.
pub(crate) fn number(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<Number>> {
    Ok(row.get::<_, Option<f64>>(column)?.map(Number::new))
}

/// How the original binds a number.
fn bound(number: Option<Number>) -> Option<f64> {
    number.map(Number::get)
}

/// A count of rows, or a limit, as `SQLite` has it.
fn as_row_count(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(",")
}

fn stored_chunk(row: &Row<'_>) -> rusqlite::Result<StoredChunk> {
    Ok(StoredChunk {
        id: row.get("id")?,
        corpus: row.get("corpus")?,
        doc_id: row.get("doc_id")?,
        seq: row.get("seq")?,
        session_id: row.get("session_id")?,
        task_id: row.get("task_id")?,
        agent_session_id: row.get("agent_session_id")?,
        role: row.get("role")?,
        text: row.get("text")?,
        content_hash: row.get("content_hash")?,
        token_estimate: whole(row, "token_estimate")?,
        ts_start: number(row, "ts_start")?,
        ts_end: number(row, "ts_end")?,
        turn_uuid_start: row.get("turn_uuid_start")?,
        turn_uuid_end: row.get("turn_uuid_end")?,
        embedded_model: row.get("embedded_model")?,
    })
}

/// A count. `SQLite` can hold one as `3.0` when the original wrote it to a column without a type.
fn whole(row: &Row<'_>, column: &str) -> rusqlite::Result<i64> {
    #[expect(clippy::cast_possible_truncation, reason = "a count has no fraction")]
    match row.get_ref(column)? {
        ValueRef::Real(value) => Ok(value as i64),
        _ => row.get(column),
    }
}

impl<'connection> RetrievalStore<'connection> {
    #[must_use]
    pub fn new(connection: &'connection Connection) -> Self {
        let store = Self {
            connection,
            vec_tables: RefCell::default(),
        };
        if has_vec_support(connection) {
            let present = INDEX_CORPORA
                .into_iter()
                .filter(|corpus| {
                    table_exists(connection, &store.table_of(*corpus)).unwrap_or(false)
                })
                .collect();
            store.vec_tables.replace(present);
        }
        store
    }

    fn rows<T>(
        &self,
        sql: &str,
        values: impl Params,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, IndexError> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let rows = statement
            .query_map(values, read)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    fn row<T>(
        &self,
        sql: &str,
        values: impl Params,
        read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Option<T>, IndexError> {
        let mut statement = self.connection.prepare_cached(sql)?;
        Ok(statement.query_row(values, read).optional()?)
    }

    fn count(&self, sql: &str, values: impl Params) -> Result<i64, IndexError> {
        Ok(self.row(sql, values, |row| row.get(0))?.unwrap_or(0))
    }

    fn run(&self, sql: &str, values: impl Params) -> rusqlite::Result<usize> {
        self.connection.prepare_cached(sql)?.execute(values)
    }

    /// Runs `work` in one transaction, or in the one that is open.
    fn write<T>(&self, work: impl FnOnce() -> Result<T, IndexError>) -> Result<T, IndexError> {
        write_transaction(self.connection, |_| work())
    }

    /// Makes the document's pieces from `from_seq` on these. A piece whose text is the same keeps its row and
    /// its vector, up to the first one that differs.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn upsert_document(
        &self,
        document: &CorpusDocumentRef,
        chunks: &[ChunkInput],
        from_seq: i64,
        stamps: &dyn Stamps,
    ) -> Result<UpsertedDocument, IndexError> {
        let (deleted_ids, tail) = self.keep_the_same(document, chunks, from_seq)?;
        Ok(UpsertedDocument {
            inserted_ids: self.insert_chunks(document, &tail, &stamps.now())?,
            deleted_ids,
        })
    }

    /// Keeps the document's pieces up to the first one that differs, and removes the rest. Gives back the rows that are
    /// gone, and the pieces that have to be inserted.
    fn keep_the_same<'chunks>(
        &self,
        document: &CorpusDocumentRef,
        chunks: &'chunks [ChunkInput],
        from_seq: i64,
    ) -> Result<(Vec<i64>, Vec<&'chunks ChunkInput>), IndexError> {
        let existing = self.existing_chunks(document, from_seq)?;
        let by_seq: HashMap<i64, &ExistingChunk> =
            existing.iter().map(|row| (row.seq, row)).collect();
        let mut divergence = from_seq;
        for incoming in chunks {
            match by_seq.get(&divergence) {
                Some(stored) if stored.content_hash == incoming.content_hash => divergence += 1,
                _ => break,
            }
        }
        let deleted_ids: Vec<i64> = existing
            .iter()
            .filter(|row| row.seq >= divergence)
            .map(|row| row.id)
            .collect();
        let kept = chunks.iter().filter(|chunk| chunk.seq < divergence);
        let reanchors: Vec<(i64, &ChunkInput)> = kept
            .filter_map(|chunk| {
                let stored = by_seq.get(&chunk.seq)?;
                let same = stored.turn_uuid_start == chunk.turn_uuid_start
                    && stored.turn_uuid_end == chunk.turn_uuid_end;
                (!same).then_some((stored.id, chunk))
            })
            .collect();
        let reown = existing.iter().any(|row| {
            row.seq < divergence
                && (row.session_id != document.session_id || row.task_id != document.task_id)
        });
        if !reanchors.is_empty() || reown {
            self.write(|| {
                for (id, chunk) in reanchors {
                    self.run(
                        "UPDATE memory_chunks SET turn_uuid_start = ?, turn_uuid_end = ? WHERE id = ?",
                        params![chunk.turn_uuid_start, chunk.turn_uuid_end, id],
                    )?;
                }
                if reown {
                    self.reown(document, from_seq, divergence)?;
                }
                Ok(())
            })?;
        }
        self.delete_chunks(&deleted_ids, &document.corpus)?;
        let tail = chunks
            .iter()
            .filter(|chunk| chunk.seq >= divergence)
            .collect();
        Ok((deleted_ids, tail))
    }

    fn existing_chunks(
        &self,
        document: &CorpusDocumentRef,
        from_seq: i64,
    ) -> Result<Vec<ExistingChunk>, IndexError> {
        self.rows(
            "SELECT id, seq, content_hash, turn_uuid_start, turn_uuid_end, session_id, task_id
             FROM memory_chunks WHERE corpus = ? AND doc_id = ? AND seq >= ? ORDER BY seq ASC",
            params![document.corpus, document.doc_id, from_seq],
            |row| {
                Ok(ExistingChunk {
                    id: row.get(0)?,
                    seq: row.get(1)?,
                    content_hash: row.get(2)?,
                    turn_uuid_start: row.get(3)?,
                    turn_uuid_end: row.get(4)?,
                    session_id: row.get(5)?,
                    task_id: row.get(6)?,
                })
            },
        )
    }

    fn reown(
        &self,
        document: &CorpusDocumentRef,
        from_seq: i64,
        to_seq: i64,
    ) -> Result<(), IndexError> {
        self.run(
            "UPDATE memory_chunks SET session_id = ?1, task_id = ?2
             WHERE corpus = ?3 AND doc_id = ?4 AND seq >= ?5 AND seq < ?6
               AND (session_id IS NOT ?1 OR task_id IS NOT ?2)",
            params![
                document.session_id,
                document.task_id,
                document.corpus,
                document.doc_id,
                from_seq,
                to_seq
            ],
        )?;
        Ok(())
    }

    fn insert_chunks(
        &self,
        document: &CorpusDocumentRef,
        chunks: &[&ChunkInput],
        now: &str,
    ) -> Result<Vec<i64>, IndexError> {
        let mut inserted = Vec::with_capacity(chunks.len());
        for batch in chunks.chunks(CHUNKS_PER_TRANSACTION) {
            self.write(|| {
                let mut insert = self.connection.prepare_cached(
                    "INSERT INTO memory_chunks
                       (corpus, doc_id, seq, session_id, task_id, agent_session_id, role, text,
                        content_hash, token_estimate, ts_start, ts_end, turn_uuid_start, turn_uuid_end,
                        embedded_model, meta_json, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?)",
                )?;
                for chunk in batch {
                    inserted.push(insert.insert(params![
                        document.corpus,
                        document.doc_id,
                        chunk.seq,
                        document.session_id,
                        document.task_id,
                        document.agent_session_id,
                        chunk.role,
                        chunk.text,
                        chunk.content_hash,
                        chunk.token_estimate,
                        bound(chunk.ts_start),
                        bound(chunk.ts_end),
                        chunk.turn_uuid_start,
                        chunk.turn_uuid_end,
                        document.meta_json,
                        now,
                    ])?);
                }
                Ok(())
            })?;
        }
        Ok(inserted)
    }

    /// # Errors
    /// When the database cannot be written.
    pub fn delete_document(&self, corpus: &str, doc_id: &str) -> Result<(), IndexError> {
        let ids = self.rows(
            "SELECT id FROM memory_chunks WHERE corpus = ? AND doc_id = ?",
            [corpus, doc_id],
            |row| row.get(0),
        )?;
        self.delete_chunks(&ids, corpus)?;
        self.write(|| {
            self.run(
                "DELETE FROM memory_index_state WHERE corpus = ? AND doc_id = ?",
                [corpus, doc_id],
            )?;
            Ok(())
        })
    }

    fn delete_chunks(&self, ids: &[i64], corpus: &str) -> Result<(), IndexError> {
        for batch in ids.chunks(DELETES_PER_TRANSACTION) {
            self.write(|| {
                self.delete_vec_rows(batch, corpus)?;
                self.connection.execute(
                    &format!(
                        "DELETE FROM memory_chunks WHERE id IN ({})",
                        placeholders(batch.len())
                    ),
                    params_from_iter(batch),
                )?;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Documents whose session was deleted, by the index state alone.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn deleted_session_documents(&self, limit: usize) -> Result<Vec<DocumentKey>, IndexError> {
        self.rows(
            "SELECT corpus, doc_id FROM memory_index_state AS state
             WHERE session_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM sessions WHERE sessions.id = state.session_id)
             LIMIT ?",
            [as_row_count(limit)],
            document_key,
        )
    }

    /// Documents whose session was deleted, by the pieces themselves. It reads every piece.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn deleted_session_chunk_documents(
        &self,
        limit: usize,
    ) -> Result<Vec<DocumentKey>, IndexError> {
        self.rows(
            "SELECT DISTINCT chunk.corpus, chunk.doc_id FROM memory_chunks AS chunk
             WHERE chunk.session_id IN (
               SELECT DISTINCT session_id FROM memory_chunks AS orphan
                WHERE session_id IS NOT NULL
                  AND NOT EXISTS (SELECT 1 FROM sessions WHERE sessions.id = orphan.session_id))
               AND NOT EXISTS (
                 SELECT 1 FROM memory_index_state AS state JOIN sessions ON sessions.id = state.session_id
                  WHERE state.corpus = chunk.corpus AND state.doc_id = chunk.doc_id)
             LIMIT ?",
            [as_row_count(limit)],
            document_key,
        )
    }

    /// Conversations of the Command Terminal that its history no longer has.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn orphaned_command_terminal_documents(
        &self,
        limit: usize,
    ) -> Result<Vec<String>, IndexError> {
        self.rows(
            "SELECT doc_id AS docId FROM memory_index_state
              WHERE corpus = ?1
                AND doc_id NOT IN (SELECT agent_session_id FROM command_terminal_history)
             UNION
             SELECT DISTINCT doc_id AS docId FROM memory_chunks
              WHERE corpus = ?1
                AND doc_id NOT IN (SELECT agent_session_id FROM command_terminal_history)
             LIMIT ?2",
            params![COMMAND_TERMINAL_CORPUS.as_str(), as_row_count(limit)],
            |row| row.get(0),
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn document_chunk_count_below(
        &self,
        corpus: &str,
        doc_id: &str,
        seq: i64,
    ) -> Result<i64, IndexError> {
        self.count(
            "SELECT count(*) FROM memory_chunks WHERE corpus = ? AND doc_id = ? AND seq < ?",
            params![corpus, doc_id, seq],
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn document_chunk_count(&self, corpus: &str, doc_id: &str) -> Result<i64, IndexError> {
        self.count(
            "SELECT count(*) FROM memory_chunks WHERE corpus = ? AND doc_id = ?",
            [corpus, doc_id],
        )
    }

    /// Makes the next run look at every document again. What is indexed stays.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn reset_index_state(&self) -> Result<(), IndexError> {
        let sql = format!(
            "DELETE FROM memory_index_state WHERE rowid IN
               (SELECT rowid FROM memory_index_state LIMIT {DELETES_PER_TRANSACTION})"
        );
        while self.write(|| Ok(self.run(&sql, [])?))? > 0 {}
        Ok(())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn index_state(
        &self,
        corpus: &str,
        doc_id: &str,
    ) -> Result<Option<IndexStateRow>, IndexError> {
        self.row(
            "SELECT * FROM memory_index_state WHERE corpus = ? AND doc_id = ?",
            [corpus, doc_id],
            |row| {
                Ok(IndexStateRow {
                    corpus: row.get("corpus")?,
                    doc_id: row.get("doc_id")?,
                    session_id: row.get("session_id")?,
                    source_path: row.get("source_path")?,
                    source_mtime_ms: number(row, "source_mtime_ms")?,
                    source_size: number(row, "source_size")?,
                    entry_count: row.get("entry_count")?,
                    chunk_count: row.get("chunk_count")?,
                    status: row.get("status")?,
                    indexed_at: row.get("indexed_at")?,
                    resume_point: row.get("resume_point")?,
                })
            },
        )
    }

    /// # Errors
    /// When the database cannot be written.
    pub fn set_index_state(&self, state: &IndexStateRow) -> Result<(), IndexError> {
        self.run(
            "INSERT INTO memory_index_state
               (corpus, doc_id, session_id, source_path, source_mtime_ms, source_size,
                entry_count, chunk_count, status, indexed_at, resume_point)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(corpus, doc_id) DO UPDATE SET
               session_id = excluded.session_id,
               source_path = excluded.source_path,
               source_mtime_ms = excluded.source_mtime_ms,
               source_size = excluded.source_size,
               entry_count = excluded.entry_count,
               chunk_count = excluded.chunk_count,
               status = excluded.status,
               indexed_at = excluded.indexed_at,
               resume_point = excluded.resume_point",
            params![
                state.corpus,
                state.doc_id,
                state.session_id,
                state.source_path,
                bound(state.source_mtime_ms),
                bound(state.source_size),
                state.entry_count,
                state.chunk_count,
                state.status,
                state.indexed_at,
                state.resume_point,
            ],
        )?;
        Ok(())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn meta(&self, key: &str) -> Result<Option<String>, IndexError> {
        self.row(
            "SELECT value FROM memory_meta WHERE key = ?",
            [key],
            |row| row.get(0),
        )
    }

    /// # Errors
    /// When the database cannot be written.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), IndexError> {
        self.run(
            "INSERT INTO memory_meta (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    fn delete_meta(&self, key: &str) -> rusqlite::Result<usize> {
        self.run("DELETE FROM memory_meta WHERE key = ?", [key])
    }

    /// The commits whose task is gone.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn commits_of_deleted_tasks(&self) -> Result<Vec<String>, IndexError> {
        self.rows(
            "SELECT doc_id FROM memory_chunks AS chunk
             WHERE corpus = 'commit' AND task_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM tasks WHERE tasks.id = chunk.task_id)",
            [],
            |row| row.get(0),
        )
    }

    /// # Errors
    /// When the database cannot be written.
    pub fn set_document_task(
        &self,
        corpus: IndexCorpus,
        doc_id: &str,
        task_id: Option<&str>,
    ) -> Result<(), IndexError> {
        self.run(
            "UPDATE memory_chunks SET task_id = ? WHERE corpus = ? AND doc_id = ?",
            params![task_id, corpus.as_str(), doc_id],
        )?;
        Ok(())
    }

    /// A task's commits, the newest first.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn commits_for_task(&self, task_id: &str) -> Result<Vec<CommitRecord>, IndexError> {
        self.rows(
            "SELECT doc_id AS sha, text, ts_start AS committedMs FROM memory_chunks
             WHERE task_id = ? AND corpus = 'commit' AND seq = 0
             ORDER BY ts_start DESC",
            [task_id],
            commit_record,
        )
    }

    /// The commits whose hash starts like this, the newest first.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn commits_by_sha_prefix(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<FoundCommit>, IndexError> {
        let lower = prefix.to_lowercase();
        // `g` comes after every hexadecimal digit.
        let upper = format!("{lower}g");
        self.rows(
            "SELECT doc_id AS sha, text, ts_start AS committedMs, task_id AS taskId FROM memory_chunks
             WHERE corpus = 'commit' AND seq = 0 AND doc_id >= ? AND doc_id < ?
             ORDER BY ts_start DESC LIMIT ?",
            params![lower, upper, as_row_count(limit)],
            |row| {
                Ok(FoundCommit {
                    commit: commit_record(row)?,
                    task_id: row.get("taskId")?,
                })
            },
        )
    }

    /// The pieces with these ids, in no certain order.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn chunks(&self, ids: &[i64]) -> Result<Vec<StoredChunk>, IndexError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT * FROM memory_chunks WHERE id IN ({})",
            placeholders(ids.len())
        );
        self.uncached_rows(&sql, params_from_iter(ids), stored_chunk)
    }

    /// For a statement whose text depends on how many values it gets.
    fn uncached_rows<T>(
        &self,
        sql: &str,
        values: impl Params,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, IndexError> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement
            .query_map(values, read)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// # Errors
    /// When the database does not answer.
    pub fn chunks_for_doc(
        &self,
        corpus: &str,
        doc_id: &str,
    ) -> Result<Vec<StoredChunk>, IndexError> {
        self.rows(
            "SELECT * FROM memory_chunks WHERE corpus = ? AND doc_id = ? ORDER BY seq ASC",
            [corpus, doc_id],
            stored_chunk,
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn chunk_text_page(
        &self,
        corpus: &str,
        doc_id: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<ChunkTextRow>, IndexError> {
        self.rows(
            "SELECT seq, text, session_id AS sessionId, task_id AS taskId, ts_end AS tsEnd
             FROM memory_chunks WHERE corpus = ? AND doc_id = ? AND seq > ? ORDER BY seq ASC LIMIT ?",
            params![corpus, doc_id, after_seq, as_row_count(limit)],
            |row| {
                Ok(ChunkTextRow {
                    seq: row.get("seq")?,
                    text: row.get("text")?,
                    session_id: row.get("sessionId")?,
                    task_id: row.get("taskId")?,
                    ts_end: number(row, "tsEnd")?,
                })
            },
        )
    }

    /// Where each document of the corpus came from, by its id, in the order the database gives them.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn index_signatures(
        &self,
        corpus: IndexCorpus,
    ) -> Result<IndexMap<String, SourceSignature>, IndexError> {
        let rows = self.rows(
            "SELECT doc_id, source_path, source_mtime_ms FROM memory_index_state WHERE corpus = ?",
            [corpus.as_str()],
            |row| {
                let signature = SourceSignature {
                    source_path: row.get("source_path")?,
                    source_mtime_ms: number(row, "source_mtime_ms")?,
                };
                Ok((row.get("doc_id")?, signature))
            },
        )?;
        Ok(rows.into_iter().collect())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn document_ids(&self, corpus: IndexCorpus) -> Result<Vec<String>, IndexError> {
        self.rows(
            "SELECT DISTINCT doc_id FROM memory_chunks WHERE corpus = ?",
            [corpus.as_str()],
            |row| row.get(0),
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn list_index_state(
        &self,
        corpus: IndexCorpus,
    ) -> Result<Vec<IndexStateStatus>, IndexError> {
        self.rows(
            "SELECT corpus, doc_id, status FROM memory_index_state WHERE corpus = ?",
            [corpus.as_str()],
            |row| {
                Ok(IndexStateStatus {
                    corpus: row.get(0)?,
                    doc_id: row.get(1)?,
                    status: row.get(2)?,
                })
            },
        )
    }
}

fn document_key(row: &Row<'_>) -> rusqlite::Result<DocumentKey> {
    Ok(DocumentKey {
        corpus: row.get(0)?,
        doc_id: row.get(1)?,
    })
}

/// The app writes the time of every commit. The original would pass on a missing one as null.
fn commit_record(row: &Row<'_>) -> rusqlite::Result<CommitRecord> {
    Ok(CommitRecord {
        sha: row.get("sha")?,
        text: row.get("text")?,
        committed_ms: number(row, "committedMs")?.unwrap_or(Number::ZERO),
    })
}
