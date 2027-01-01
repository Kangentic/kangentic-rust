//! What the index knows of a project's tasks, and what git knows of one.

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_commands::app::{Knowledge, TaskKnowledgeRead};
use kangentic_retrieval_index::search::task_knowledge::TaskKnowledge;
use kangentic_retrieval_index::worker::calls::{CallTimeout, RetrievalRequest, call};
use kangentic_shared_content::retrieval::answer_agent::task_summaries_on;
use kangentic_shared_types::GitTaskChangesResult;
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

impl Knowledge for ProjectContext {
    fn of_tasks<'a>(&'a self, task_ids: &'a [String]) -> LocalBoxFuture<'a, TaskKnowledgeRead> {
        Box::pin(self.task_knowledge(task_ids))
    }
}

impl ProjectContext {
    async fn task_knowledge(&self, task_ids: &[String]) -> TaskKnowledgeRead {
        let settings = self.app.settings.load().knowledge_graph;
        let indexing = settings
            .as_ref()
            .and_then(|settings| settings.indexing_enabled);
        if indexing == Some(false) {
            return TaskKnowledgeRead::IndexOff;
        }
        let request = ReadTaskKnowledge {
            project_id: self.project_id.clone(),
            task_ids: task_ids.to_vec(),
        };
        let known = call(&*self.app.retrieval, &request, CallTimeout::Interactive).await;
        TaskKnowledgeRead::IndexOn {
            // Whether new summaries are written. The ones there are show either way.
            summaries_on: task_summaries_on(settings.as_ref()),
            by_task: known.unwrap_or_else(|error| {
                tracing::warn!("[MCP] could not read task knowledge: {error}");
                IndexMap::new()
            }),
        }
    }

    /// `readTaskChanges`, without links to the commits.
    ///
    /// # Errors
    /// When git did not say.
    pub async fn task_changes(&self, task_id: &str) -> Result<GitTaskChangesResult, ContextError> {
        self.app.task_work.changes(&self.project_id, task_id).await
    }
}
