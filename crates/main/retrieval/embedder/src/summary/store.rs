//! The table of the summaries, one for each finished task (`summary-store.ts`).

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_retrieval_index::search::task_knowledge::{TaskRecords, TaskSummary};
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::store::index_counts::SummaryCountSource;
use kangentic_shared_types::{Number, SummaryChoice, SummaryChoiceCount};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::sources::{rank_changed_files, task_change_texts};
use crate::commit::{commit_subject_of, subject_for_agents};

/// A summary to keep, with what wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryRow {
    pub task_id: String,
    pub summary: String,
    /// What it was written from ([`summary_input_hash`](super::prompt::summary_input_hash)).
    pub input_hash: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub created_at: String,
}

/// The finished tasks' summaries that something other than this choice wrote.
macro_rules! not_written_with {
    () => {
        "WHERE task_id IN (SELECT t.id FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id WHERE w.role = 'done')
           AND NOT (agent = ? AND model IS ? AND effort IS ?)"
    };
}

pub struct SummaryStore<'connection>(&'connection Connection);

impl<'connection> SummaryStore<'connection> {
    #[must_use]
    pub const fn new(connection: &'connection Connection) -> Self {
        Self(connection)
    }

    fn count_of(&self, sql: &str, parameters: impl rusqlite::Params) -> Result<i64, IndexError> {
        Ok(self
            .0
            .prepare_cached(sql)?
            .query_row(parameters, |row| row.get(0))?)
    }

    /// What each task's summary was written from, by the task's id.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn input_hashes(&self) -> Result<HashMap<String, String>, IndexError> {
        let mut statement = self
            .0
            .prepare_cached("SELECT task_id, input_hash FROM memory_task_summaries")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The summaries of these tasks, by the task's id. A task without one is not in it.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn summaries_for(
        &self,
        task_ids: &[String],
    ) -> Result<IndexMap<String, String>, IndexError> {
        let entries = self.entries_for(task_ids)?;
        Ok(entries
            .into_iter()
            .map(|(task_id, summary)| (task_id, summary.text))
            .collect())
    }

    /// The same, with when each was written.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn entries_for(
        &self,
        task_ids: &[String],
    ) -> Result<IndexMap<String, TaskSummary>, IndexError> {
        let mut statement = self.0.prepare_cached(
            "SELECT summary, created_at FROM memory_task_summaries WHERE task_id = ?",
        )?;
        let mut entries = IndexMap::new();
        for task_id in task_ids {
            let entry = statement
                .query_row([task_id], |row| summary_at(row, 0))
                .optional()?;
            if let Some(entry) = entry {
                entries.insert(task_id.clone(), entry);
            }
        }
        Ok(entries)
    }

    /// Every summary, by the task's id.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn all(&self) -> Result<IndexMap<String, TaskSummary>, IndexError> {
        let mut statement = self
            .0
            .prepare_cached("SELECT task_id, summary, created_at FROM memory_task_summaries")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, summary_at(row, 1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// # Errors
    /// When the database does not take it.
    pub fn write(&self, entry: &SummaryRow) -> Result<(), IndexError> {
        self.0
            .prepare_cached(
                "INSERT INTO memory_task_summaries (task_id, summary, input_hash, agent, model, effort, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(task_id) DO UPDATE SET
                   summary = excluded.summary,
                   input_hash = excluded.input_hash,
                   agent = excluded.agent,
                   model = excluded.model,
                   effort = excluded.effort,
                   created_at = excluded.created_at",
            )?
            .execute(params![
                entry.task_id,
                entry.summary,
                entry.input_hash,
                entry.agent,
                entry.model,
                entry.effort,
                entry.created_at,
            ])?;
        Ok(())
    }

    /// Marks the finished tasks' summaries that something else than `choice` wrote, so that the next pass writes
    /// them again. Each stays and is found until then. How many were marked.
    ///
    /// # Errors
    /// When the database does not take it.
    pub fn mark_for_rewrite(&self, choice: &SummaryChoice) -> Result<usize, IndexError> {
        const SQL: &str = concat!(
            "UPDATE memory_task_summaries SET input_hash = '' ",
            not_written_with!()
        );
        Ok(self.0.prepare_cached(SQL)?.execute(params![
            choice.agent,
            choice.model,
            choice.effort
        ])?)
    }

    /// How many [`mark_for_rewrite`](Self::mark_for_rewrite) would mark.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn count_not_written_with(&self, choice: &SummaryChoice) -> Result<i64, IndexError> {
        const SQL: &str = concat!(
            "SELECT COUNT(*) FROM memory_task_summaries ",
            not_written_with!()
        );
        self.count_of(SQL, params![choice.agent, choice.model, choice.effort])
    }

    /// Removes the summaries of tasks that are gone. How many there were.
    ///
    /// # Errors
    /// When the database does not take it.
    pub fn remove_orphans(&self) -> Result<usize, IndexError> {
        Ok(self
            .0
            .prepare_cached(
                "DELETE FROM memory_task_summaries WHERE task_id NOT IN (SELECT id FROM tasks)",
            )?
            .execute([])?)
    }

    /// # Errors
    /// When the database does not answer.
    pub fn count(&self) -> Result<i64, IndexError> {
        self.count_of("SELECT COUNT(*) FROM memory_task_summaries", [])
    }

    /// Changes with every summary that is written or removed: how many there are, and when the last was written.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn fingerprint(&self) -> Result<String, IndexError> {
        let mut statement = self
            .0
            .prepare_cached("SELECT COUNT(*), MAX(created_at) FROM memory_task_summaries")?;
        let (count, latest): (i64, Option<String>) =
            statement.query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(format!("{count}:{}", latest.unwrap_or_default()))
    }
}

/// The summary and its time, from this column on.
fn summary_at(row: &Row<'_>, column: usize) -> rusqlite::Result<TaskSummary> {
    Ok(TaskSummary {
        text: row.get(column)?,
        written_at: row.get(column + 1)?,
    })
}

impl SummaryCountSource for SummaryStore<'_> {
    fn awaiting_rewrite(&self) -> Result<i64, IndexError> {
        self.count_of(
            "SELECT COUNT(*) FROM memory_task_summaries d
             JOIN tasks t ON t.id = d.task_id JOIN swimlanes w ON w.id = t.swimlane_id
             WHERE w.role = 'done' AND d.input_hash = ''",
            [],
        )
    }

    /// The most first. Only of tasks that are finished now.
    fn written_with(&self) -> Result<Vec<SummaryChoiceCount>, IndexError> {
        let mut statement = self.0.prepare_cached(
            "SELECT d.agent, d.model, d.effort, COUNT(*) AS count
             FROM memory_task_summaries d
             JOIN tasks t ON t.id = d.task_id JOIN swimlanes w ON w.id = t.swimlane_id
             WHERE w.role = 'done'
             GROUP BY d.agent, d.model, d.effort
             ORDER BY count DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(SummaryChoiceCount {
                agent: row.get(0)?,
                model: row.get(1)?,
                effort: row.get(2)?,
                count: Number::from(row.get::<_, u32>(3)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// What `task_knowledge` reads of a task's summary, changed files and commits.
#[derive(Debug, Clone, Copy, Default)]
pub struct IndexedTaskRecords;

impl TaskRecords for IndexedTaskRecords {
    fn summaries(
        &self,
        connection: &Connection,
        task_ids: &[String],
    ) -> Result<HashMap<String, TaskSummary>, IndexError> {
        let entries = SummaryStore::new(connection).entries_for(task_ids)?;
        Ok(entries.into_iter().collect())
    }

    fn changed_files(
        &self,
        connection: &Connection,
        task_id: &str,
    ) -> Result<Vec<String>, IndexError> {
        Ok(rank_changed_files(&task_change_texts(connection, task_id)?))
    }

    fn commit_subject(&self, record: &str) -> String {
        subject_for_agents(commit_subject_of(record))
    }
}
