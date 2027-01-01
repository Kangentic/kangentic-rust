//! The searches the app asks the worker for (`retrieval-queries.ts`). A search the worker cannot do now finds
//! nothing.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_shared_types::{CommandTerminalHistorySearchHit, Number};
use serde::{Deserialize, Serialize};

use crate::search::board_task_facts::BoardTaskFacts;
use crate::search::memory_search::{ProjectRef, TranscriptSearchHit};
use crate::search::query_vectors::{QueryVectors, embed_query_texts};
use crate::search::related_work::RelatedWork;
use crate::types::Embedder;
use crate::worker::calls::{CallError, CallTimeout, RetrievalCalls, call, request};

/// What a tool answers while the worker is not there.
pub const INDEX_RESTARTING: &str =
    "The Knowledge Graph index is restarting. Try again in a moment.";

/// A commit that matches a search (`CommitHit` of `commit-search.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitHit {
    pub sha: String,
    pub subject: String,
    pub committed_ms: Number,
    pub task_id: Option<String>,
    pub display_id: Option<Number>,
    pub task_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCommitHit {
    #[serde(flatten)]
    pub commit: CommitHit,
    pub project_name: String,
}

/// The related work of one project, with what is known of its tasks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedRelatedWork {
    pub related: RelatedWork,
    pub session_id_by_doc_key: IndexMap<String, String>,
    pub facts_by_task_id: IndexMap<String, BoardTaskFacts>,
    pub summary_by_task_id: IndexMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchConversations {
    pub query: String,
    pub projects: Vec<ProjectRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub k: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub query_vectors: Option<QueryVectors>,
}
request!(SearchConversations, "search.conversations" => Vec<TranscriptSearchHit>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCommandTerminalConversations {
    pub project_id: String,
    pub query: String,
}
request!(SearchCommandTerminalConversations, "search.commandTerminalConversations" => Vec<CommandTerminalHistorySearchHit>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCommits {
    pub projects: Vec<ProjectRef>,
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}
request!(SearchCommits, "search.commits" => Vec<ProjectCommitHit>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankRelated {
    pub project_id: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyword_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_task_id: Option<String>,
    pub query_vectors: Option<QueryVectors>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
    pub with_extras: bool,
}
request!(RankRelated, "related.rank" => RankedRelatedWork);

/// A search in the recorded conversations of these projects.
pub struct ConversationSearchRequest<'a> {
    pub query: &'a str,
    pub projects: &'a [ProjectRef],
    pub embedder: Option<&'a dyn Embedder>,
    pub limit: Option<usize>,
    pub task_id: Option<&'a str>,
    pub embed_wait_ms: Option<u64>,
}

pub struct RankRelatedWorkRequest<'a> {
    pub project_id: &'a str,
    pub question: &'a str,
    pub keyword_text: Option<&'a str>,
    pub exclude_task_id: Option<&'a str>,
    pub embedder: Option<&'a dyn Embedder>,
    /// The texts whose vectors the search by meaning uses.
    pub vector_texts: &'a [String],
    pub embed_wait_ms: Option<u64>,
    pub rows: Option<usize>,
    pub with_extras: bool,
}

/// What a search found, and whether it found nothing because the worker is not there. The original tells its
/// caller through `onUnavailable`.
#[derive(Debug, Clone, PartialEq)]
pub struct Searched<Hit> {
    pub hits: Vec<Hit>,
    pub unavailable: bool,
}

impl<Hit> Searched<Hit> {
    const fn nothing() -> Self {
        Self {
            hits: Vec::new(),
            unavailable: false,
        }
    }

    fn of(answer: Result<Vec<Hit>, CallError>, what: &str) -> Self {
        match answer {
            Ok(hits) => Self {
                hits,
                unavailable: false,
            },
            Err(error) => {
                tracing::warn!("[retrieval] {what} search unavailable: {error}");
                Self {
                    hits: Vec::new(),
                    unavailable: error.is_unavailable(),
                }
            }
        }
    }
}

/// Asks the worker to search.
#[derive(Clone)]
pub struct RetrievalQueries {
    calls: Arc<dyn RetrievalCalls>,
    searched_by_meaning: Arc<dyn Fn() + Send + Sync>,
}

impl RetrievalQueries {
    /// `searched_by_meaning` hears of each search that used vectors (`trackFeatureUsed('semantic_memory')`).
    #[must_use]
    pub fn new(
        calls: Arc<dyn RetrievalCalls>,
        searched_by_meaning: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            calls,
            searched_by_meaning,
        }
    }

    async fn vectors(
        &self,
        embedder: Option<&dyn Embedder>,
        texts: &[String],
        wait_ms: Option<u64>,
    ) -> Option<QueryVectors> {
        let vectors = embed_query_texts(embedder, texts, wait_ms).await?;
        if !vectors.vectors.is_empty() {
            (self.searched_by_meaning)();
        }
        Some(vectors)
    }

    pub async fn search_conversations(
        &self,
        request: &ConversationSearchRequest<'_>,
    ) -> Searched<TranscriptSearchHit> {
        let query = kangentic_shared_domain::js::trim(request.query);
        if query.is_empty() || request.projects.is_empty() {
            return Searched::nothing();
        }
        let query_vectors = self
            .vectors(request.embedder, &[query.to_owned()], request.embed_wait_ms)
            .await;
        let request = SearchConversations {
            query: query.to_owned(),
            projects: request.projects.to_vec(),
            k: request.limit,
            task_id: request.task_id.map(str::to_owned),
            query_vectors,
        };
        let answer = call(&*self.calls, &request, CallTimeout::Interactive).await;
        Searched::of(answer, "conversation")
    }

    pub async fn search_command_terminal_conversations(
        &self,
        project_id: &str,
        query: &str,
    ) -> Vec<CommandTerminalHistorySearchHit> {
        let request = SearchCommandTerminalConversations {
            project_id: project_id.to_owned(),
            query: query.to_owned(),
        };
        let answer = call(&*self.calls, &request, CallTimeout::Interactive).await;
        Searched::of(answer, "Command Terminal").hits
    }

    pub async fn search_commits(
        &self,
        projects: &[ProjectRef],
        query: &str,
        task_id: Option<&str>,
    ) -> Searched<ProjectCommitHit> {
        if projects.is_empty() {
            return Searched::nothing();
        }
        let request = SearchCommits {
            projects: projects.to_vec(),
            query: query.to_owned(),
            task_id: task_id.map(str::to_owned),
        };
        let answer = call(&*self.calls, &request, CallTimeout::Interactive).await;
        Searched::of(answer, "commit")
    }

    /// None when the worker is not there.
    ///
    /// # Errors
    /// When the worker could not rank.
    pub async fn rank_related_work(
        &self,
        request: &RankRelatedWorkRequest<'_>,
    ) -> Result<Option<RankedRelatedWork>, CallError> {
        let query_vectors = self
            .vectors(
                request.embedder,
                request.vector_texts,
                request.embed_wait_ms,
            )
            .await;
        let request = RankRelated {
            project_id: request.project_id.to_owned(),
            question: request.question.to_owned(),
            keyword_text: request.keyword_text.map(str::to_owned),
            exclude_task_id: request.exclude_task_id.map(str::to_owned),
            query_vectors,
            rows: request.rows,
            with_extras: request.with_extras,
        };
        match call(&*self.calls, &request, CallTimeout::Interactive).await {
            Ok(ranked) => Ok(Some(ranked)),
            Err(CallError::Unavailable(reason)) => {
                tracing::warn!("[retrieval] related work unavailable: {reason}");
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}
