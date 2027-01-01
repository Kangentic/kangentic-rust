//! What the index knows of a task: its summary, its commits and the files it changed (`task-knowledge.ts`).

use std::collections::HashMap;

use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_shared_domain::js;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::store::RetrievalStore;
use crate::store::connection::IndexError;

pub const TASK_KNOWLEDGE_COMMITS: usize = 3;
pub const TASK_KNOWLEDGE_FILES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSummary {
    pub text: String,
    pub written_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownCommit {
    pub sha: String,
    pub subject: String,
    pub committed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskKnowledge {
    pub summary: Option<TaskSummary>,
    /// The newest first.
    pub commits: Vec<KnownCommit>,
    pub commit_count: usize,
    pub changed_files: Vec<String>,
    pub changed_file_count: usize,
}

/// The most of each that is listed. None for all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskKnowledgeLimits {
    pub commits: Option<usize>,
    pub files: Option<usize>,
}

impl Default for TaskKnowledgeLimits {
    fn default() -> Self {
        Self {
            commits: Some(TASK_KNOWLEDGE_COMMITS),
            files: Some(TASK_KNOWLEDGE_FILES),
        }
    }
}

/// What the other parts of the index keep of a task.
pub trait TaskRecords {
    /// The summaries of these tasks, by the task's id (`SummaryStore.entriesFor`).
    ///
    /// # Errors
    /// When the database does not answer.
    fn summaries(
        &self,
        connection: &Connection,
        task_ids: &[String],
    ) -> Result<HashMap<String, TaskSummary>, IndexError>;

    /// The files a task changed, the most changed first (`rankChangedFiles` of `createTaskChangeTextsReader`).
    ///
    /// # Errors
    /// When the database does not answer.
    fn changed_files(
        &self,
        connection: &Connection,
        task_id: &str,
    ) -> Result<Vec<String>, IndexError>;

    /// The subject line of a commit's record (`subjectForAgents` of `commitSubjectOf`).
    fn commit_subject(&self, record: &str) -> String;
}

/// # Errors
/// When the database does not answer.
pub fn read_task_knowledge(
    connection: &Connection,
    task_ids: &[String],
    limits: TaskKnowledgeLimits,
    records: &dyn TaskRecords,
) -> Result<IndexMap<String, TaskKnowledge>, IndexError> {
    let mut knowledge = IndexMap::new();
    if task_ids.is_empty() {
        return Ok(knowledge);
    }
    let store = RetrievalStore::new(connection);
    let summaries = records.summaries(connection, task_ids)?;
    for task_id in task_ids {
        let commits = store.commits_for_task(task_id)?;
        let commit_count = commits.len();
        let commits = commits
            .into_iter()
            .take(limits.commits.unwrap_or(usize::MAX))
            .map(|commit| KnownCommit {
                subject: records.commit_subject(&commit.text),
                committed_at: iso_time(commit.committed_ms.get()),
                sha: commit.sha,
            })
            .collect();
        let mut changed_files = records.changed_files(connection, task_id)?;
        let changed_file_count = changed_files.len();
        changed_files.truncate(limits.files.unwrap_or(usize::MAX));
        knowledge.insert(
            task_id.clone(),
            TaskKnowledge {
                summary: summaries.get(task_id).cloned(),
                commits,
                commit_count,
                changed_files,
                changed_file_count,
            },
        );
    }
    Ok(knowledge)
}

/// `new Date(ms).toISOString()`. The original fails on a time no `Date` holds, which git never writes.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a Date cuts the fraction off, too"
)]
fn iso_time(ms: f64) -> String {
    js::to_iso_string(Timestamp::from_millisecond(ms as i64).unwrap_or_default())
}
