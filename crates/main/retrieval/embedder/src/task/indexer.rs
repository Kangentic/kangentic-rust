//! Keeps the passages of the tasks in step with the board (`task-indexer.ts`): one document for each task and for
//! each item of the backlog.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_retrieval_index::retrieval_service::TaskSweepResult;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_shared_types::Number;
use rusqlite::{Connection, Row};

use super::record::{
    TASK_RECORD_VERSION, TaskRecordSource, parse_labels, record_changed_ms, task_record_chunks,
};
use crate::sweep::{Record, Removal, Sweeps, Tally, document, slice_label, text_units};

/// What the document of a backlog item starts with, so that it is no task's id.
pub const BACKLOG_DOC_PREFIX: &str = "backlog:";

/// Every task with its summary, then every item of the backlog.
///
/// # Errors
/// When the tasks cannot be read. A database without a backlog has none.
pub fn read_task_record_sources(
    connection: &Connection,
) -> Result<Vec<TaskRecordSource>, IndexError> {
    let mut tasks = connection.prepare(
        "SELECT t.id, t.title, t.description, t.labels, t.created_at, t.updated_at, d.summary, d.created_at
         FROM tasks t LEFT JOIN memory_task_summaries d ON d.task_id = t.id",
    )?;
    let tasks = tasks.query_map([], |row| {
        let source = read_source(row)?;
        Ok(TaskRecordSource {
            task_id: Some(source.doc_id.clone()),
            summary: row.get(6)?,
            summary_at: row.get(7)?,
            ..source
        })
    })?;
    let mut sources: Vec<TaskRecordSource> = tasks.collect::<Result<_, _>>()?;
    // The original takes any failure for a database without a backlog. The sweep then removes the items it had.
    sources.extend(read_backlog(connection).unwrap_or_default());
    Ok(sources)
}

fn read_backlog(connection: &Connection) -> rusqlite::Result<Vec<TaskRecordSource>> {
    let mut items = connection.prepare(
        "SELECT id, title, description, labels, created_at, updated_at FROM backlog_tasks",
    )?;
    let items = items.query_map([], |row| {
        let source = read_source(row)?;
        Ok(TaskRecordSource {
            doc_id: format!("{BACKLOG_DOC_PREFIX}{}", source.doc_id),
            ..source
        })
    })?;
    items.collect()
}

fn read_source(row: &Row<'_>) -> rusqlite::Result<TaskRecordSource> {
    let labels: Option<String> = row.get(3)?;
    Ok(TaskRecordSource {
        doc_id: row.get(0)?,
        title: row.get(1)?,
        description: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        labels: parse_labels(labels.as_deref()),
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        ..TaskRecordSource::default()
    })
}

impl<Projects: ProjectDatabases> Sweeps<Projects> {
    /// Brings the tasks of a project up to date (`sweepTaskRecords`).
    ///
    /// # Errors
    /// When the index stops answering after the board was read.
    pub async fn sweep_task_records(
        &self,
        project_id: &str,
        should_continue: impl Fn() -> bool + Send + Sync,
    ) -> Result<TaskSweepResult, IndexError> {
        const CORPUS: IndexCorpus = IndexCorpus::Task;
        let source_path = format!("task-record-v{TASK_RECORD_VERSION}");
        let mut result = TaskSweepResult::default();
        let Some(database) = self.projects.open(project_id) else {
            tracing::warn!(
                "[retrieval] task record sweep could not read the board: it did not open"
            );
            return Ok(result);
        };
        let read = database.with(|connection| {
            let sources = time_sync_work(&self.timer, "records:task-read", || {
                read_task_record_sources(connection)
            })?;
            let signatures = time_sync_work(&self.timer, "records:task-signatures", || {
                RetrievalStore::new(connection).index_signatures(CORPUS)
            })?;
            Ok((sources, signatures))
        });
        let (sources, signatures) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!("[retrieval] task record sweep could not read the board: {error}");
                return Ok(result);
            }
        };

        let changed_ms = |source: &TaskRecordSource| {
            record_changed_ms(&source.updated_at, source.summary_at.as_deref(), &self.zone)
        };
        let is_current = |source: &TaskRecordSource| {
            signatures.get(&source.doc_id).is_some_and(|known| {
                known.source_path.as_ref() == Some(&source_path)
                    && known.source_mtime_ms == changed_ms(source)
            })
        };
        let stale: Vec<&TaskRecordSource> = sources
            .iter()
            .filter(|source| !is_current(source))
            .collect();
        let written = Arc::new(Tally::default());
        let prepare = |_: &Connection, source: &&TaskRecordSource| {
            let chunks = task_record_chunks(source, &self.zone);
            let units = text_units(&chunks);
            let mut document = document(CORPUS, &source.doc_id);
            document.task_id.clone_from(&source.task_id);
            let record = Record {
                document,
                chunks,
                source_path: source_path.clone(),
                source_mtime_ms: changed_ms(source),
                source_size: Number::from(units),
                entry_count: 1,
            };
            let named = format!("task record {}", source.doc_id);
            Ok(Some(record.prepare(units, named, &self.stamps, &written)))
        };
        let label = slice_label!("records:task-slice");
        let finished = self
            .write(&database, &stale, prepare, label, &should_continue)
            .await;
        result.indexed = written.done();
        if !finished {
            return Ok(result);
        }

        // One that was deleted, or that left the backlog and is a task with an id of its own now.
        let live: HashSet<&str> = sources
            .iter()
            .map(|source| source.doc_id.as_str())
            .collect();
        let removed = Arc::new(Tally::default());
        let removal = Removal {
            label: slice_label!("records:task-remove"),
            named: "task record ",
            tally: Arc::clone(&removed),
        };
        self.remove_gone(
            &database,
            CORPUS,
            &signatures,
            &live,
            removal,
            &should_continue,
        )
        .await?;
        result.removed = removed.done();
        Ok(result)
    }
}
