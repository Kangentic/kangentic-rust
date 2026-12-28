//! The backlog and its priorities.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::{present, required};
use crate::{Number, TaskIssueLink};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklogTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub priority: Number,
    pub labels: Vec<String>,
    pub position: Number,
    #[serde(deserialize_with = "required")]
    pub assignee: Option<String>,
    #[serde(deserialize_with = "required")]
    pub due_date: Option<String>,
    #[serde(deserialize_with = "required")]
    pub item_type: Option<String>,
    #[serde(deserialize_with = "required")]
    pub external_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub external_source: Option<String>,
    #[serde(deserialize_with = "required")]
    pub external_url: Option<String>,
    /// The saved source's `repository` the item was imported from (see `Task.external_repository`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub external_repository: Option<Option<String>>,
    #[serde(deserialize_with = "required")]
    pub sync_status: Option<String>,
    #[serde(deserialize_with = "required")]
    pub external_metadata: Option<IndexMap<String, Value>>,
    pub attachment_count: Number,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklogAttachment {
    pub id: String,
    pub backlog_task_id: String,
    pub filename: String,
    pub file_path: String,
    pub media_type: String,
    pub size_bytes: Number,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklogTaskCreateInputPendingAttachment {
    pub filename: String,
    pub data: String,
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogTaskCreateInput {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    /// The saved source's `repository` (see `Task.external_repository`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_metadata: Option<IndexMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_attachments: Option<Vec<BacklogTaskCreateInputPendingAttachment>>,
    /// Issues the item is linked to (a demoted task's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_links: Option<Vec<TaskIssueLink>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklogTaskUpdateInputPendingAttachment {
    pub filename: String,
    pub data: String,
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogTaskUpdateInput {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_attachments: Option<Vec<BacklogTaskUpdateInputPendingAttachment>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogPromoteInput {
    pub backlog_task_ids: Vec<String>,
    pub target_swimlane_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogDemoteInput {
    pub task_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
}

/// One of [`DEFAULT_PRIORITY_CONFIG`]'s levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DefaultPriority {
    pub label: &'static str,
    pub color: &'static str,
}

/// The priority levels a board starts with. A task's priority is an index into it.
pub const DEFAULT_PRIORITY_CONFIG: [DefaultPriority; 5] = [
    DefaultPriority {
        label: "None",
        color: "#6b7280",
    },
    DefaultPriority {
        label: "Low",
        color: "#3b82f6",
    },
    DefaultPriority {
        label: "Medium",
        color: "#eab308",
    },
    DefaultPriority {
        label: "High",
        color: "#f97316",
    },
    DefaultPriority {
        label: "Urgent",
        color: "#ef4444",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_priorities() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "default-priority-config") {
            case.assert_returns(&DEFAULT_PRIORITY_CONFIG);
        }
    }
}
