//! What the index knows of a project's tasks, and what git knows of one.

use indexmap::IndexMap;
use kangentic_search_index::calls::{CallTimeout, RetrievalRequest, call};
use kangentic_search_index::task_knowledge::TaskKnowledge;
use kangentic_shared_content::retrieval::answer_agent::task_summaries_on;
use kangentic_shared_types::{GitTaskChangesResult, SessionSummary};
use serde::{Deserialize, Serialize};

use super::{ContextError, ProjectContext};

/// `task.knowledge`: what the index has of these tasks, by their ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskKnowledge {
    pub project_id: String,
    pub task_ids: Vec<String>,
}

impl RetrievalRequest for ReadTaskKnowledge {
    const METHOD: &'static str = "task.knowledge";
    type Answer = IndexMap<String, TaskKnowledge>;
}

/// `sessions.summaries`: what every task's sessions came to, by the tasks' ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSessionSummaries {
    pub project_id: String,
}

impl RetrievalRequest for ReadSessionSummaries {
    const METHOD: &'static str = "sessions.summaries";
    type Answer = IndexMap<String, SessionSummary>;
}

/// `TaskKnowledgeRead`
#[derive(Debug, Clone)]
pub enum TaskKnowledgeRead {
    IndexOff,
    IndexOn {
        /// Whether new summaries are written. The ones there are show either way.
        summaries_on: bool,
        by_task: IndexMap<String, TaskKnowledge>,
    },
}

impl ProjectContext {
    /// `readTaskKnowledge`. A read that fails answers that nothing is known.
    pub async fn task_knowledge(&self, task_ids: &[String]) -> TaskKnowledgeRead {
        let settings = self.app.settings.load().knowledge_graph;
        let indexing = settings.as_ref().and_then(|settings| settings.indexing_enabled);
        if indexing == Some(false) {
            return TaskKnowledgeRead::IndexOff;
        }
        let request = ReadTaskKnowledge {
            project_id: self.project_id.clone(),
            task_ids: task_ids.to_vec(),
        };
        let known = call(&*self.app.retrieval, &request, CallTimeout::Interactive).await;
        TaskKnowledgeRead::IndexOn {
            summaries_on: task_summaries_on(settings.as_ref()),
            by_task: known.unwrap_or_else(|error| {
                tracing::warn!("[MCP] could not read task knowledge: {error}");
                IndexMap::new()
            }),
        }
    }

    /// `listSessionSummaries`
    ///
    /// # Errors
    /// When the search worker is not there, or could not read them.
    pub async fn session_summaries(&self) -> Result<IndexMap<String, SessionSummary>, ContextError> {
        let request = ReadSessionSummaries {
            project_id: self.project_id.clone(),
        };
        Ok(call(&*self.app.retrieval, &request, CallTimeout::Interactive).await?)
    }

    /// `readTaskChanges`, without links to the commits.
    ///
    /// # Errors
    /// When git did not say.
    pub async fn task_changes(&self, task_id: &str) -> Result<GitTaskChangesResult, ContextError> {
        self.app.task_work.changes(&self.project_id, task_id).await
    }
}
