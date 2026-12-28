//! Windows of their own for one surface of the app.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::present;
use crate::text_enum::string_enum;
use crate::{ArtifactsPlace, GitDiffRange, GitDiffScope, GitDiffStatus, Number, ViewerVersionRef};

string_enum! {
    pub enum PopOutKind {
        Stats = "stats",
        Changes = "changes",
        Browser = "browser",
        Monitor = "monitor",
        ChangesFile = "changes-file",
        KnowledgeGraph = "knowledge-graph",
        CommandTerminal = "command-terminal",
        Workflows = "workflows",
        Shell = "shell",
        TaskDetail = "task-detail",
    }
}

/// A task's own window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutTaskParams {
    pub task_id: String,
    pub project_id: String,
}

/// One file's diff in a window of its own. Everything past the ids and the path is what the opener already
/// knew, so the window can read the file at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutChangesFileParams {
    pub task_id: String,
    pub project_id: String,
    /// The file, from the repository's root, with `/`.
    pub file_path: String,
    /// Not read when `commit_oid` is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<GitDiffScope>,
    /// Shows the file's diff in this one commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_oid: Option<String>,
    /// Shows the file's diff over a completed task's whole range. Not read when `commit_oid` is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<GitDiffRange>,
    pub project_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub base_branch: String,
    pub status: GitDiffStatus,
    /// The path before a rename or a copy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub binary: bool,
    pub task_display_id: Number,
    pub task_title: String,
}

/// A window that belongs to a project: the Command Terminal, detached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutProjectParams {
    pub project_id: String,
    pub project_name: String,
    /// The Command Terminal to show in a window that is already open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_session_id: Option<String>,
}

/// The Workflows page, detached, and the workflow it showed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutWorkflowsParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow_id: Option<String>,
}

/// A whole task in a window of its own, and where its Artifacts view stood.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutTaskDetailParams {
    pub task_id: String,
    pub project_id: String,
    /// The Artifacts view was showing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts_view: Option<bool>,
    /// The artifact it had open. Missing on the overview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifact_id: Option<String>,
    /// The version it showed. Missing for the latest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<ViewerVersionRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<ArtifactsPlace>,
    pub task_display_id: Number,
    pub task_title: String,
}

/// Which window a pop-out is, `{ kind, params }` in JSON. A kind with nothing to say has empty params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "params", rename_all = "kebab-case")]
pub enum PopOutDescriptor {
    Stats {},
    Changes(PopOutTaskParams),
    Browser(PopOutTaskParams),
    Monitor {},
    ChangesFile(PopOutChangesFileParams),
    KnowledgeGraph {},
    CommandTerminal(PopOutProjectParams),
    Workflows(PopOutWorkflowsParams),
    /// The task id names the shell's owner, which can be a Command Terminal.
    Shell(PopOutTaskParams),
    TaskDetail(PopOutTaskDetailParams),
}

impl PopOutDescriptor {
    /// The window's kind.
    #[must_use]
    pub const fn kind(&self) -> PopOutKind {
        match self {
            Self::Stats {} => PopOutKind::Stats,
            Self::Changes(_) => PopOutKind::Changes,
            Self::Browser(_) => PopOutKind::Browser,
            Self::Monitor {} => PopOutKind::Monitor,
            Self::ChangesFile(_) => PopOutKind::ChangesFile,
            Self::KnowledgeGraph {} => PopOutKind::KnowledgeGraph,
            Self::CommandTerminal(_) => PopOutKind::CommandTerminal,
            Self::Workflows(_) => PopOutKind::Workflows,
            Self::Shell(_) => PopOutKind::Shell,
            Self::TaskDetail(_) => PopOutKind::TaskDetail,
        }
    }
}

/// What a window built ahead of its open hears when an open takes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopOutAdoption {
    pub descriptor: PopOutDescriptor,
    /// What the opener already showed, for the window to draw before its own first read answers. The surface
    /// checks its shape.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub seed: Option<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn names_the_kind_each_sample_was_written_under() {
        let cases = load(env!("CARGO_MANIFEST_DIR"), "samples-pop-out");
        let case = cases
            .iter()
            .find(|case| case.argument::<String>(0) == "PopOutDescriptor")
            .unwrap();
        let mut seen = Vec::new();
        for text in case.argument::<Vec<String>>(1) {
            let kind = serde_json::from_str::<PopOutDescriptor>(&text)
                .unwrap()
                .kind();
            assert_eq!(
                serde_json::from_str::<Value>(&text).unwrap()["kind"],
                kind.as_str()
            );
            if !seen.contains(&kind) {
                seen.push(kind);
            }
        }
        assert_eq!(
            seen.len(),
            PopOutKind::ALL.len(),
            "no sample of some kind: {seen:?}"
        );
    }
}
