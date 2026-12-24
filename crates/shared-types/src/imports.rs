//! Issues imported from a tracker.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{BacklogTask, Number, OrUnknown};

string_enum! {
    /// Discriminator for board integration providers.
    pub enum ExternalSource {
        GithubIssues = "github_issues",
        GithubProjects = "github_projects",
        AzureDevops = "azure_devops",
        Asana = "asana",
        Jira = "jira",
        Linear = "linear",
        Trello = "trello",
        ObsidianNotes = "obsidian_notes",
        ObsidianChecklist = "obsidian_checklist",
        Gitlab = "gitlab",
        Bitbucket = "bitbucket",
        Script = "script",
    }
}

string_enum! {
    pub enum ImportSourceScopeKind {
        Project = "project",
        Group = "group",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSource {
    pub id: String,
    pub source: OrUnknown<ExternalSource>,
    /// The source's display name in Import Tasks.
    pub label: String,
    pub repository: String,
    pub url: String,
    pub created_at: String,
    /// A label put on every backlog item this source imports, on top of the item's own labels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_label: Option<String>,
    /// What the source names, for a provider whose one source type covers more than one kind (a
    /// GitLab project or group).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_kind: Option<OrUnknown<ImportSourceScopeKind>>,
    /// The server the source lives on, when it is not the provider's own cloud (a self-managed
    /// GitLab), so two servers with the same path read apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

string_enum! {
    pub enum ExternalIssueStateCategory {
        Open = "open",
        Closed = "closed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalIssue {
    pub external_id: String,
    pub external_source: OrUnknown<ExternalSource>,
    pub external_url: String,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    #[serde(deserialize_with = "required")]
    pub assignee: Option<String>,
    pub state: String,
    /// Normalized open/closed bucket, stamped by each adapter's mapper from its own state
    /// vocabulary.
    pub state_category: OrUnknown<ExternalIssueStateCategory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_item_type: Option<String>,
    /// The id the provider shows people (Linear's `ENG-214`, a Jira key like `ENG-142`), when it
    /// differs from `externalId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_id: Option<String>,
    /// The provider's priority as a priority NAME ("Urgent", "High"...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// Due date as `YYYY-MM-DD`, carried to the backlog item on import.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
    /// The state's place on the provider's board, left to right, so the Import dialog's Status
    /// filter lists states in board order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_order: Option<Number>,
    pub created_at: String,
    pub updated_at: String,
    pub already_imported: bool,
    pub attachment_count: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_attachments: Option<Vec<FileAttachmentRef>>,
}

/// Reference to an attachment to download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAttachmentRef {
    pub url: String,
    pub filename: String,
    pub size_bytes: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_ref: Option<String>,
}

string_enum! {
    pub enum ImportFetchInputState {
        Open = "open",
        Closed = "closed",
        All = "all",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFetchInput {
    pub source: OrUnknown<ExternalSource>,
    pub repository: String,
    pub page: Number,
    pub per_page: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<ImportFetchInputState>,
    /// ISO 8601 remote-change watermark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFetchResult {
    pub issues: Vec<ExternalIssue>,
    pub total_count: Number,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportExecuteInputIssue {
    pub external_id: String,
    pub external_url: String,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    #[serde(deserialize_with = "required")]
    pub assignee: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_attachments: Option<Vec<FileAttachmentRef>>,
    /// `ExternalIssue.priority`: a priority name matched against the project's scale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// ExternalIssue.workItemType.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    /// See ExternalIssue.dueDate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportExecuteInput {
    pub source: OrUnknown<ExternalSource>,
    pub repository: String,
    /// The saved source being imported from, whose `taskLabel` goes on every item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// The Label the Import dialog held.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_label: Option<String>,
    pub issues: Vec<ImportExecuteInputIssue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportExecuteResult {
    pub imported: Number,
    pub skipped_duplicates: Number,
    pub skipped_attachments: Number,
    /// How many items imported without their deferred per-item detail (Azure DevOps comments)
    /// because the hydrate step failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_unavailable: Option<Number>,
    pub items: Vec<BacklogTask>,
}

/// Read the persisted remote-item cache for a source, with no network access.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCacheQuery {
    pub source: OrUnknown<ExternalSource>,
    pub repository: String,
    /// The project whose cache to read, captured when the user opened the dialog.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

string_enum! {
    pub enum ImportReconcileInputMode {
        Incremental = "incremental",
        Full = "full",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReconcileInput {
    pub source: OrUnknown<ExternalSource>,
    pub repository: String,
    /// The project whose cache to read, captured when the user opened the dialog.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// 'incremental' (default) fetches only items changed since the cache's high-water mark; 'full'
    /// re-fetches everything and prunes items the remote no longer has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<ImportReconcileInputMode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportCachedResult {
    pub issues: Vec<ExternalIssue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReconcileResult {
    pub issues: Vec<ExternalIssue>,
    pub added: Number,
    pub updated: Number,
    pub removed: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportCheckCliResult {
    pub available: bool,
    pub authenticated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
