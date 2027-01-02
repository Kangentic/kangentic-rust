//! Projects, their groups, their folders and what a search in them finds.

use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Number, ProjectRemote};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectGroup {
    pub id: String,
    pub name: String,
    pub position: Number,
    pub is_collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectGroupCreateInput {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(deserialize_with = "required")]
    pub github_url: Option<String>,
    pub default_agent: String,
    /// Project-level default model, applied below the column override and above the CLI default.
    #[serde(deserialize_with = "required")]
    pub default_model: Option<String>,
    /// Project-level default effort/reasoning level.
    #[serde(deserialize_with = "required")]
    pub default_effort: Option<String>,
    #[serde(deserialize_with = "required")]
    pub group_id: Option<String>,
    pub position: Number,
    /// Set when the project's repo and agents live on an SSH host (#913).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub remote: Option<Option<ProjectRemote>>,
    pub last_opened: String,
    pub created_at: String,
}

string_enum! {
    pub enum ProjectSearchEntryKind {
        File = "file",
        Directory = "directory",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSearchEntry {
    pub path: String,
    pub kind: ProjectSearchEntryKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSearchEntriesInput {
    pub cwd: String,
    pub query: String,
    pub limit: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSearchEntriesResult {
    pub entries: Vec<ProjectSearchEntry>,
    pub truncated: bool,
}

string_enum! {
    /// How `relocate` treats the project folder.
    pub enum ProjectRelocateMode {
        Repoint = "repoint",
        Move = "move",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ProjectRelocateOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<ProjectRelocateMode>,
}

string_enum! {
    /// Non-fatal conditions a relocation can finish with.
    pub enum ProjectRelocateWarning {
        SourceDeleteFailed = "source-delete-failed",
    }
}

/// A folder Kangentic was deleting that is still on this computer: a deleted project's, or a Done task's worktree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolderLeft {
    pub path: String,
    /// Main sent the failure to error reporting in this run.
    pub reported: bool,
    /// The entry inside `path` that would not go. `None` when that is not known, or is `path` itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDeleteResult {
    /// Null when nothing of the project's own folder is left.
    #[serde(deserialize_with = "required")]
    pub folder_left: Option<ProjectFolderLeft>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRelocateResult {
    pub project: Project,
    pub warnings: Vec<ProjectRelocateWarning>,
}

string_enum! {
    pub enum ProjectMoveProgressPhase {
        Moving = "moving",
        Copying = "copying",
    }
}

/// Progress pushed to the renderer while a one-step move is in flight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMoveProgress {
    pub project_id: String,
    pub phase: ProjectMoveProgressPhase,
    pub copied_entries: Number,
    pub total_entries: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectCreateInput {
    pub name: String,
    pub path: String,
    /// A project whose repo is on an SSH host (#913): `path` is its local shell folder.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub remote: Option<Option<ProjectRemote>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub default_model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub default_effort: Option<Option<String>>,
}

/// Optional overrides for project creation at open-by-path time (the Add project dialog).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOpenByPathOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
}

/// Read-only probe of a candidate project folder, returned by `projects.probePath`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPathProbe {
    pub exists: bool,
    pub is_directory: bool,
    pub is_git_repo: bool,
    pub is_inside_worktree: bool,
    /// False for an unborn HEAD (a freshly initialised repo) and for anything that is not a git
    /// repo.
    pub has_commits: bool,
    /// Current branch name, or null when not a git repo or HEAD is unreadable.
    #[serde(deserialize_with = "required")]
    pub current_branch: Option<String>,
    /// The folder's basename, offered as the dialog's default project name.
    pub suggested_name: String,
    /// id of an already-registered project at this exact path, or null.
    #[serde(deserialize_with = "required")]
    pub already_registered_project_id: Option<String>,
}

/// Outcome of `projects.ensureGit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectEnsureGitResult {
    pub ok: bool,
    /// True only when `git init` actually ran.
    pub created: bool,
    #[serde(deserialize_with = "required")]
    pub error: Option<String>,
}
