//! What the messages ask of the search worker by themselves. The worker answers both
//! (`worker/answer-prepare.ts` and `worker/methods.ts`).

use std::collections::HashMap;

use kangentic_retrieval_index::answer::answer_tasks::AnswerTaskTable;
use kangentic_retrieval_index::search::query_vectors::QueryVectors;
use kangentic_retrieval_index::search::related_work::ProjectRelatedWork;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_shared_types::{KnowledgeGraphGranularity, Number};
use serde::{Deserialize, Serialize};

/// A project a question is asked across.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskedProject {
    pub id: String,
    pub name: String,
    /// What leads its tickets. None when the question is about one project.
    pub ref_prefix: Option<String>,
}

/// `answer.prepare` (`AnswerPrepareParams`): everything of the index that an answer is made from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareAnswer {
    pub projects: Vec<AskedProject>,
    pub granularity: KnowledgeGraphGranularity,
    /// The conversations inside the map's filters. None when nothing is filtered.
    pub scope_doc_keys: Option<Vec<String>>,
    pub question: String,
    /// The earlier questions of the chat.
    pub anchor_questions: Vec<String>,
    /// The tasks the answer before was about.
    pub pinned_keys: Vec<String>,
    pub query_vectors: Option<QueryVectors>,
    /// Whether the source code is searched too.
    pub code: bool,
    /// The chat's session holds a table already.
    pub primed: bool,
    pub summary_names_on: bool,
}

/// How far the worker got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PreparedStatus {
    Ready,
    /// No project has a map yet.
    MapBuilding,
    /// There is nothing to answer from.
    NoRows,
}

/// A conversation inside the map's filters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInScope {
    pub doc_key: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedAnswer {
    pub status: PreparedStatus,
    /// Every task inside the filters, with its facts as they are now.
    pub table: AnswerTaskTable,
    pub nodes_in_scope: Vec<NodeInScope>,
    pub related: ProjectRelatedWork,
    /// The summaries of the related tasks, by `<project id>:<task id>`.
    pub summaries: HashMap<String, String>,
}

impl RetrievalRequest for PrepareAnswer {
    const METHOD: &'static str = "answer.prepare";
    type Answer = PreparedAnswer;
}

/// `projects.summaries`: what the index of each project holds. None for one that cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummarizeProjects {
    pub project_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIndexSummaryRow {
    pub project_id: String,
    pub conversations: Number,
    pub task_records: Number,
    pub last_indexed_at: Option<String>,
}

impl RetrievalRequest for SummarizeProjects {
    const METHOD: &'static str = "projects.summaries";
    type Answer = Vec<Option<ProjectIndexSummaryRow>>;
}
