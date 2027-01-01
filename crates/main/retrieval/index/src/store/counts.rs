//! How much is stored, and what the board says of the documents.

use std::collections::HashMap;

use jiff::tz::TimeZone;
use kangentic_shared_types::{KnowledgeGraphNodeOutcome, Number};
use rusqlite::{Row, params, params_from_iter};
use serde::{Deserialize, Serialize};

use super::{RetrievalStore, as_row_count, number, placeholders};
use crate::search::board_task_facts::{BoardTaskFacts, board_task_facts, outcome_of};
use crate::search::corpora::IndexCorpus;
use crate::store::connection::IndexError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentChunkTotals {
    pub corpus: String,
    pub doc_id: String,
    pub chunk_count: i64,
    pub embedded_count: i64,
}

/// A conversation, and what the board and its session say of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentMetadata {
    pub corpus: String,
    pub doc_id: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub title: Option<String>,
    pub display_id: Option<Number>,
    pub agent: Option<String>,
    /// What the session ran with, not what was set for it.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub duration_ms: Option<Number>,
    pub cost_usd: Option<Number>,
    pub tokens: Option<Number>,
    pub last_activity_ms: Option<Number>,
    pub outcome: Option<KnowledgeGraphNodeOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIndexSummary {
    pub conversations: i64,
    pub task_records: i64,
    pub last_indexed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusTotals {
    pub corpus: String,
    pub documents: i64,
    pub chunks: i64,
    pub embedded_chunks: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusProgress {
    pub documents: i64,
    pub chunks: i64,
    pub embedded: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryCounts {
    pub written: i64,
    pub finished_tasks: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationOwner {
    pub doc_id: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardTaskTitle {
    pub task_id: String,
    pub display_id: Option<Number>,
    pub title: String,
}

fn corpus_count(row: &Row<'_>) -> rusqlite::Result<(String, i64)> {
    Ok((row.get(0)?, row.get(1)?))
}

impl RetrievalStore<'_> {
    /// # Errors
    /// When the database does not answer.
    pub fn document_chunk_totals(
        &self,
        corpora: &[IndexCorpus],
    ) -> Result<Vec<DocumentChunkTotals>, IndexError> {
        if corpora.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT corpus, doc_id, COUNT(*),
                    SUM(CASE WHEN embedded_model IS NOT NULL THEN 1 ELSE 0 END)
             FROM memory_chunks
             WHERE corpus IN ({})
             GROUP BY corpus, doc_id",
            placeholders(corpora.len())
        );
        self.rows(&sql, corpus_values(corpora), |row| {
            Ok(DocumentChunkTotals {
                corpus: row.get(0)?,
                doc_id: row.get(1)?,
                chunk_count: row.get(2)?,
                embedded_count: row.get(3)?,
            })
        })
    }

    /// When each document of the corpus was indexed last, by its id.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn document_index_times(
        &self,
        corpus: IndexCorpus,
    ) -> Result<HashMap<String, String>, IndexError> {
        let rows = self.rows(
            "SELECT doc_id, indexed_at FROM memory_index_state WHERE corpus = ?",
            [corpus.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(rows.into_iter().collect())
    }

    /// A text that changes when a conversation was indexed, got a vector or was started.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn coverage_fingerprint(&self) -> Result<String, IndexError> {
        let (chunks, max_id) = self.count_and_last_id(
            "SELECT COUNT(*), COALESCE(MAX(id), 0) FROM memory_chunks WHERE corpus = 'conversation'",
        )?;
        let embedded = self.count(
            "SELECT COUNT(*) FROM memory_chunks WHERE embedded_model IS NOT NULL AND +corpus = 'conversation'",
            [],
        )?;
        let states = self.rows(
            "SELECT status, COUNT(*) AS count, MAX(indexed_at) AS latest
             FROM memory_index_state WHERE corpus = 'conversation' GROUP BY status ORDER BY status",
            [],
            |row| {
                let (status, count) = corpus_count(row)?;
                let latest: Option<String> = row.get(2)?;
                Ok(format!("{status}:{count}:{}", latest.unwrap_or_default()))
            },
        )?;
        let sessions = self.count(
            "SELECT COUNT(DISTINCT agent_session_id) FROM sessions WHERE agent_session_id IS NOT NULL",
            [],
        )?;
        Ok(format!(
            "{chunks}|{max_id}|{embedded}|{}|{sessions}",
            states.join(",")
        ))
    }

    fn count_and_last_id(&self, sql: &str) -> Result<(i64, i64), IndexError> {
        let counted = self.row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(counted.unwrap_or_default())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn max_chunk_id(&self, corpus: IndexCorpus) -> Result<i64, IndexError> {
        self.count(
            "SELECT COALESCE(MAX(id), 0) FROM memory_chunks WHERE corpus = ?",
            [corpus.as_str()],
        )
    }

    /// The conversations the project's sessions had.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn known_conversation_doc_ids(&self) -> Result<Vec<String>, IndexError> {
        self.rows(
            "SELECT DISTINCT agent_session_id FROM sessions WHERE agent_session_id IS NOT NULL",
            [],
            |row| row.get(0),
        )
    }

    /// The conversations after `after_doc_id`, in the order of their ids. All of them without a limit.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn document_metadata(
        &self,
        after_doc_id: &str,
        limit: Option<usize>,
    ) -> Result<Vec<DocumentMetadata>, IndexError> {
        // Ordered by both columns, as the index is, so that a page does not read the rest.
        self.rows(
            "SELECT c.corpus AS corpus,
                    c.doc_id AS docId,
                    MAX(c.session_id) AS sessionId,
                    MAX(c.task_id) AS taskId,
                    MAX(t.title) AS title,
                    MAX(t.display_id) AS displayId,
                    MAX(s.session_type) AS agent,
                    MAX(COALESCE(s.applied_model, s.model_display_name)) AS model,
                    MAX(s.applied_effort) AS effort,
                    MAX(s.total_duration_ms) AS durationMs,
                    MAX(s.total_cost_usd) AS costUsd,
                    MAX(COALESCE(s.total_input_tokens, 0) + COALESCE(s.total_output_tokens, 0)) AS tokens,
                    MAX(c.ts_end) AS lastActivityMs,
                    MAX(CASE
                      WHEN w.role = 'done' OR t.archived_at IS NOT NULL THEN 'done'
                      WHEN t.id IS NULL THEN NULL
                      ELSE 'active'
                    END) AS outcome
             FROM memory_chunks c
             LEFT JOIN tasks t ON t.id = c.task_id
             LEFT JOIN swimlanes w ON w.id = t.swimlane_id
             LEFT JOIN sessions s ON s.id = c.session_id
             WHERE c.corpus = 'conversation' AND c.doc_id > ?
             GROUP BY c.corpus, c.doc_id
             ORDER BY c.corpus, c.doc_id
             LIMIT ?",
            params![after_doc_id, limit.map_or(-1, as_row_count)],
            |row| {
                let outcome: Option<String> = row.get("outcome")?;
                Ok(DocumentMetadata {
                    corpus: row.get("corpus")?,
                    doc_id: row.get("docId")?,
                    session_id: row.get("sessionId")?,
                    task_id: row.get("taskId")?,
                    title: row.get("title")?,
                    display_id: number(row, "displayId")?,
                    agent: row.get("agent")?,
                    model: row.get("model")?,
                    effort: row.get("effort")?,
                    duration_ms: number(row, "durationMs")?,
                    cost_usd: number(row, "costUsd")?,
                    tokens: number(row, "tokens")?,
                    last_activity_ms: number(row, "lastActivityMs")?,
                    outcome: outcome.as_deref().map(outcome_of),
                })
            },
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn project_index_summary(&self) -> Result<ProjectIndexSummary, IndexError> {
        let documents_in = |corpus: IndexCorpus| {
            self.count(
                "SELECT COUNT(*) FROM (SELECT DISTINCT doc_id FROM memory_chunks WHERE corpus = ?)",
                [corpus.as_str()],
            )
        };
        let last_indexed_at: Option<Option<String>> = self.row(
            "SELECT MAX(indexed_at) FROM memory_index_state WHERE corpus = 'conversation'",
            [],
            |row| row.get(0),
        )?;
        Ok(ProjectIndexSummary {
            conversations: documents_in(IndexCorpus::Conversation)?,
            task_records: documents_in(IndexCorpus::Task)?,
            last_indexed_at: last_indexed_at.flatten(),
        })
    }

    /// Every corpus that has a document.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn corpus_totals(&self) -> Result<Vec<CorpusTotals>, IndexError> {
        let documents = self.rows(
            "SELECT corpus, COUNT(*) FROM (SELECT DISTINCT corpus, doc_id FROM memory_chunks) GROUP BY corpus",
            [],
            corpus_count,
        )?;
        let by_corpus = |sql: &str| -> Result<HashMap<String, i64>, IndexError> {
            Ok(self.rows(sql, [], corpus_count)?.into_iter().collect())
        };
        let chunks = by_corpus("SELECT corpus, COUNT(*) FROM memory_chunks GROUP BY corpus")?;
        let embedded = by_corpus(
            "SELECT corpus, COUNT(*) FROM memory_chunks WHERE embedded_model IS NOT NULL GROUP BY +corpus",
        )?;
        let of =
            |counts: &HashMap<String, i64>, corpus: &str| counts.get(corpus).copied().unwrap_or(0);
        Ok(documents
            .into_iter()
            .map(|(corpus, documents)| CorpusTotals {
                documents,
                chunks: of(&chunks, &corpus),
                embedded_chunks: of(&embedded, &corpus),
                corpus,
            })
            .collect())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn corpus_progress(
        &self,
        corpus: IndexCorpus,
        model_tag: &str,
    ) -> Result<CorpusProgress, IndexError> {
        Ok(CorpusProgress {
            documents: self.count(
                "SELECT COUNT(*) FROM memory_index_state WHERE corpus = ?",
                [corpus.as_str()],
            )?,
            chunks: self.count(
                "SELECT COUNT(*) FROM memory_chunks WHERE corpus = ?",
                [corpus.as_str()],
            )?,
            embedded: self.count(
                "SELECT COUNT(*) FROM memory_chunks WHERE embedded_model = ? AND corpus = ?",
                [model_tag, corpus.as_str()],
            )?,
        })
    }

    /// # Errors
    /// When the database does not answer.
    pub fn corpus_text_bytes(&self, corpora: &[IndexCorpus]) -> Result<i64, IndexError> {
        if corpora.is_empty() {
            return Ok(0);
        }
        let sql = format!(
            "SELECT COALESCE(SUM(octet_length(text)), 0) FROM memory_chunks WHERE corpus IN ({})",
            placeholders(corpora.len())
        );
        self.count(&sql, corpus_values(corpora))
    }

    /// A text that changes when anything was indexed or got a vector.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn corpus_fingerprint(&self) -> Result<String, IndexError> {
        let (chunks, max_id) =
            self.count_and_last_id("SELECT COUNT(*), COALESCE(MAX(id), 0) FROM memory_chunks")?;
        let embedded = self.count(
            "SELECT COUNT(*) FROM memory_chunks WHERE embedded_model IS NOT NULL",
            [],
        )?;
        Ok(format!("{chunks}|{max_id}|{embedded}"))
    }

    /// The finished tasks, and how many of them have a summary.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn summary_counts(&self) -> Result<SummaryCounts, IndexError> {
        Ok(SummaryCounts {
            written: self.count(
                "SELECT COUNT(*) FROM memory_task_summaries d
                 JOIN tasks t ON t.id = d.task_id JOIN swimlanes w ON w.id = t.swimlane_id
                 WHERE w.role = 'done'",
                [],
            )?,
            finished_tasks: self.count(
                "SELECT COUNT(*) FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id WHERE w.role = 'done'",
                [],
            )?,
        })
    }

    /// # Errors
    /// When the database does not answer.
    pub fn conversation_owners(&self) -> Result<Vec<ConversationOwner>, IndexError> {
        self.rows(
            "SELECT doc_id, MAX(session_id), MAX(task_id)
             FROM memory_chunks
             WHERE corpus = 'conversation'
             GROUP BY doc_id",
            [],
            |row| {
                Ok(ConversationOwner {
                    doc_id: row.get(0)?,
                    session_id: row.get(1)?,
                    task_id: row.get(2)?,
                })
            },
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn board_task_titles(&self) -> Result<Vec<BoardTaskTitle>, IndexError> {
        self.rows(
            "SELECT id, display_id AS displayId, title FROM tasks",
            [],
            |row| {
                Ok(BoardTaskTitle {
                    task_id: row.get("id")?,
                    display_id: number(row, "displayId")?,
                    title: row.get("title")?,
                })
            },
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn board_task_facts(&self, zone: &TimeZone) -> Result<Vec<BoardTaskFacts>, IndexError> {
        board_task_facts(self.connection, zone)
    }
}

fn corpus_values(corpora: &[IndexCorpus]) -> impl rusqlite::Params {
    params_from_iter(corpora.iter().map(|corpus| corpus.as_str()))
}
