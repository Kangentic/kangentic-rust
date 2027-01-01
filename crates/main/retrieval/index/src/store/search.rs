//! Finding pieces, by their words and by their meaning.

use std::collections::HashSet;

use indexmap::IndexMap;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter};
use serde::{Deserialize, Serialize};

use super::{RetrievalStore, as_row_count, number, placeholders};
use crate::search::corpora::{IndexCorpus, index_corpus};
use crate::store::connection::IndexError;
use crate::store::vectors::vector_bytes;
use crate::types::{ChunkPlacement, LexicalHit, SemanticHit};

/// How many pieces one statement asks for.
const PLACEMENT_BATCH: usize = 500;

/// A piece and its place in the list of its corpus, from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkRank {
    pub chunk_id: i64,
    pub rank: usize,
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

impl RetrievalStore<'_> {
    /// The pieces that match a full-text query, the best first. An empty `task_id` counts as none.
    ///
    /// # Errors
    /// When the query is not one, or the database does not answer.
    pub fn search_lexical(
        &self,
        match_query: &str,
        limit: usize,
        corpora: &[IndexCorpus],
        task_id: Option<&str>,
    ) -> Result<Vec<LexicalHit>, IndexError> {
        if corpora.is_empty() {
            return Ok(Vec::new());
        }
        let task_id = task_id.filter(|id| !id.is_empty());
        let task_filter = task_id.map_or("", |_| "AND memory_chunks.task_id = ?");
        // `CROSS JOIN` makes SQLite read the full-text index first, whatever it would choose.
        let sql = format!(
            "SELECT memory_chunks_fts.rowid AS id,
                    snippet(memory_chunks_fts, 0, '', '', '\u{2026}', 12) AS snip,
                    bm25(memory_chunks_fts) AS score
             FROM memory_chunks_fts
             CROSS JOIN memory_chunks ON memory_chunks.id = memory_chunks_fts.rowid
             WHERE memory_chunks_fts MATCH ? AND memory_chunks.corpus IN ({}) {task_filter}
             ORDER BY score
             LIMIT ?",
            placeholders(corpora.len())
        );
        let mut values = vec![text(match_query)];
        values.extend(corpora.iter().map(|corpus| text(corpus.as_str())));
        values.extend(task_id.map(text));
        values.push(Value::Integer(as_row_count(limit)));
        let mut hits = self.rows(&sql, params_from_iter(values), |row| {
            Ok(LexicalHit {
                chunk_id: row.get(0)?,
                rank: 0,
                snippet: row.get(1)?,
                bm25: row.get(2)?,
            })
        })?;
        for (index, hit) in hits.iter_mut().enumerate() {
            hit.rank = index + 1;
        }
        Ok(hits)
    }

    /// The best pieces of each corpus, up to its own limit, from one search.
    ///
    /// # Errors
    /// When the query is not one, or the database does not answer.
    pub fn search_lexical_per_corpus(
        &self,
        match_query: &str,
        limits: &IndexMap<IndexCorpus, usize>,
    ) -> Result<IndexMap<IndexCorpus, Vec<ChunkRank>>, IndexError> {
        let mut by_corpus: IndexMap<IndexCorpus, Vec<ChunkRank>> = IndexMap::new();
        if limits.is_empty() {
            return Ok(by_corpus);
        }
        let sql = format!(
            "SELECT memory_chunks_fts.rowid AS id, memory_chunks.corpus AS corpus, bm25(memory_chunks_fts) AS score
             FROM memory_chunks_fts
             CROSS JOIN memory_chunks ON memory_chunks.id = memory_chunks_fts.rowid
             WHERE memory_chunks_fts MATCH ? AND memory_chunks.corpus IN ({})
             ORDER BY score",
            placeholders(limits.len())
        );
        let values =
            std::iter::once(match_query).chain(limits.keys().map(|corpus| corpus.as_str()));
        let rows: Vec<(i64, String)> = self.rows(&sql, params_from_iter(values), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        for (chunk_id, corpus) in rows {
            let Some(corpus) = index_corpus(&corpus) else {
                continue;
            };
            let found = by_corpus.get(&corpus).map_or(0, Vec::len);
            if found < limits.get(&corpus).copied().unwrap_or(0) {
                by_corpus.entry(corpus).or_default().push(ChunkRank {
                    chunk_id,
                    rank: found + 1,
                });
            }
        }
        Ok(by_corpus)
    }

    /// The task whose conversation had this phrase first, when that was no later than `at_or_before_ms`.
    ///
    /// # Errors
    /// When the phrase is not a query, or the database does not answer.
    pub fn first_task_mentioning(
        &self,
        phrase: &str,
        at_or_before_ms: f64,
    ) -> Result<Option<String>, IndexError> {
        self.row(
            "SELECT memory_chunks.task_id AS taskId, MIN(COALESCE(memory_chunks.ts_start, memory_chunks.ts_end)) AS firstMs
             FROM memory_chunks_fts
             CROSS JOIN memory_chunks ON memory_chunks.id = memory_chunks_fts.rowid
             WHERE memory_chunks_fts MATCH ? AND memory_chunks.corpus = 'conversation' AND memory_chunks.task_id IS NOT NULL
             GROUP BY memory_chunks.task_id
             HAVING firstMs IS NOT NULL AND firstMs <= ?
             ORDER BY firstMs ASC
             LIMIT 1",
            params![phrase, at_or_before_ms],
            |row| row.get(0),
        )
    }

    /// The pieces nearest to a question's vector, the nearest first. None when the stored vectors are of
    /// another model, because the two cannot be compared.
    ///
    /// # Errors
    /// When the vector has another length than the stored ones, or the database does not answer.
    pub fn search_semantic(
        &self,
        query: &[f32],
        limit: usize,
        corpora: &[IndexCorpus],
        model_tag: &str,
    ) -> Result<Vec<SemanticHit>, IndexError> {
        if !self.vec_holds_model(model_tag)? {
            return Ok(Vec::new());
        }
        let bytes = vector_bytes(query);
        let mut merged: Vec<(i64, f64)> = Vec::new();
        for &corpus in corpora {
            if !self.vec_tables.borrow().contains(&corpus) {
                continue;
            }
            let sql = format!(
                "SELECT rowid AS id, distance FROM {}
                 WHERE embedding MATCH ? AND k = ?
                 ORDER BY distance",
                self.table_of(corpus)
            );
            merged.extend(self.rows(&sql, params![bytes, as_row_count(limit)], |row| {
                // A distance that is no number comes as NULL, which JavaScript sorts as 0.
                Ok((row.get(0)?, row.get::<_, Option<f64>>(1)?.unwrap_or(0.0)))
            })?);
        }
        if corpora.len() > 1 {
            merged.sort_by(|left, right| left.1.total_cmp(&right.1));
        }
        let hits = merged.into_iter().take(limit).enumerate();
        Ok(hits
            .map(|(index, (chunk_id, distance))| SemanticHit {
                chunk_id,
                rank: index + 1,
                distance,
            })
            .collect())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn chunk_ids_for_task(&self, task_id: &str) -> Result<HashSet<i64>, IndexError> {
        let ids = self.rows(
            "SELECT id FROM memory_chunks WHERE task_id = ?",
            [task_id],
            |row| row.get(0),
        )?;
        Ok(ids.into_iter().collect())
    }

    /// Where these pieces belong.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn chunk_placements(&self, ids: &[i64]) -> Result<Vec<ChunkPlacement>, IndexError> {
        let mut placements = Vec::with_capacity(ids.len());
        for batch in ids.chunks(PLACEMENT_BATCH) {
            let sql = format!(
                "SELECT id, corpus, doc_id AS docId, session_id AS sessionId, task_id AS taskId,
                        ts_start AS tsStart, turn_uuid_start AS turnUuidStart
                 FROM memory_chunks WHERE id IN ({})",
                placeholders(batch.len())
            );
            placements.extend(self.uncached_rows(&sql, params_from_iter(batch), |row| {
                Ok(ChunkPlacement {
                    id: row.get("id")?,
                    corpus: row.get("corpus")?,
                    doc_id: row.get("docId")?,
                    session_id: row.get("sessionId")?,
                    task_id: row.get("taskId")?,
                    ts_start: number(row, "tsStart")?,
                    turn_uuid_start: row.get("turnUuidStart")?,
                })
            })?);
        }
        Ok(placements)
    }
}
