//! What these screens ask the core, besides what the stores do.

use kangentic_core_link::Request;
use kangentic_shared_types::ipc;
use serde::{Deserialize, Serialize};

/// `knowledgeGraph.taskSummary`: what the task set out to do and did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSummary {
    pub project_id: String,
    pub task_id: String,
}

impl Request for TaskSummary {
    const NAME: &'static str = ipc::KNOWLEDGE_GRAPH_TASK_SUMMARY;
    type Answer = Option<String>;
}
