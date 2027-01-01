//! Whether a new task can have a worktree, and the line under its branch that says where the agent will work.

use kangentic_i18n::{Message, Piece, Text, msg, pieces, text};
use kangentic_shared_domain::js;
use kangentic_shared_types::ProjectPathProbe;
use serde::{Deserialize, Serialize};

/// Why a task cannot have a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorktreeBlocker {
    NotARepo,
    NestedWorktree,
    NoCommits,
    RemoteAgent,
}

/// What was found in the project's folder, as far as worktrees go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeProbe {
    pub is_git_repo: bool,
    pub is_inside_worktree: bool,
    pub has_commits: bool,
}

impl From<&ProjectPathProbe> for WorktreeProbe {
    fn from(probe: &ProjectPathProbe) -> Self {
        Self {
            is_git_repo: probe.is_git_repo,
            is_inside_worktree: probe.is_inside_worktree,
            has_commits: probe.has_commits,
        }
    }
}

/// `None` allows a worktree, and also stands for a folder that was not looked at yet.
#[must_use]
pub const fn resolve_worktree_blocker(
    probe: Option<WorktreeProbe>,
    remote_agent: bool,
) -> Option<WorktreeBlocker> {
    if remote_agent {
        return Some(WorktreeBlocker::RemoteAgent);
    }
    match probe {
        Some(WorktreeProbe {
            is_git_repo: false, ..
        }) => Some(WorktreeBlocker::NotARepo),
        Some(WorktreeProbe {
            is_inside_worktree: true,
            ..
        }) => Some(WorktreeBlocker::NestedWorktree),
        Some(WorktreeProbe {
            has_commits: false, ..
        }) => Some(WorktreeBlocker::NoCommits),
        _ => None,
    }
}

impl WorktreeBlocker {
    /// The reason, for the switch that is off.
    #[must_use]
    pub const fn message(self) -> Message {
        match self {
            Self::NotARepo => msg!("Not a git repository"),
            Self::NestedWorktree => msg!("The project folder is itself a git worktree"),
            Self::NoCommits => msg!("No commits yet"),
            Self::RemoteAgent => msg!("The agent runs on a remote server"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchHintInput {
    pub custom_branch_name: String,
    pub branch_exists: bool,
    /// Whether the task gets a worktree, all settings counted.
    pub effective_worktree: bool,
    pub effective_base_branch: String,
    /// Whether the user picked the base branch for this task.
    pub base_branch_pinned: bool,
    /// The branch the project's folder is on.
    pub current_branch: Option<String>,
    pub blocker: Option<WorktreeBlocker>,
}

/// A part of the hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HintPart {
    Text(String),
    /// A branch's name, drawn in the code font and never broken over two lines.
    Branch(String),
}

/// Where the agent will work, and on which branch.
#[must_use]
pub fn compute_branch_hint(input: &BranchHintInput) -> Vec<HintPart> {
    let branch = js::trim(&input.custom_branch_name);
    let base = input.effective_base_branch.as_str();
    let current = input.current_branch.as_deref();
    let in_worktree = input.effective_worktree;
    let runs_on = |branch: &str| {
        hint(
            &text!(
                "Runs in the project folder on {branchPill}",
                branchPill = BRANCH_TAG
            ),
            branch,
            "",
        )
    };
    let hint = |text: Text| hint(&text, branch, base);
    match input.blocker {
        Some(WorktreeBlocker::RemoteAgent) => {
            return hint(msg!("Runs on the remote server").into());
        }
        Some(_) => return hint(msg!("Runs in the project folder").into()),
        None => {}
    }
    if !branch.is_empty() && input.branch_exists {
        if in_worktree {
            return hint(text!(
                "{branchPill} exists and will be checked out in a new worktree",
                branchPill = BRANCH_TAG
            ));
        }
        if current == Some(branch) {
            return runs_on(branch);
        }
        return hint(text!(
            "{branchPill} exists and will be checked out in the project folder",
            branchPill = BRANCH_TAG
        ));
    }
    if !branch.is_empty() {
        return hint(if in_worktree {
            text!(
                "{branchPill} will be created from {basePill} in a new worktree",
                branchPill = BRANCH_TAG,
                basePill = BASE_TAG
            )
        } else {
            text!(
                "{branchPill} will be created from {basePill} in the project folder",
                branchPill = BRANCH_TAG,
                basePill = BASE_TAG
            )
        });
    }
    if in_worktree {
        return hint(text!(
            "Auto-generated branch will be created from {basePill} in a new worktree",
            basePill = BASE_TAG
        ));
    }
    if input.base_branch_pinned && current != Some(base) {
        return hint(text!(
            "{basePill} will be checked out in the project folder",
            basePill = BASE_TAG
        ));
    }
    match current.filter(|current| !current.is_empty()) {
        Some(current) => runs_on(current),
        None => hint(msg!("Runs in the project folder").into()),
    }
}

// Stand in for the two names while the text is made, so a name with a tag in it stays a name.
const BRANCH_TAG: &str = "<branch/>";
const BASE_TAG: &str = "<base/>";

fn hint(text: &Text, branch: &str, base: &str) -> Vec<HintPart> {
    let part = |piece| match piece {
        Piece::Element { name, .. } if name == "branch" => HintPart::Branch(branch.to_owned()),
        Piece::Element { .. } => HintPart::Branch(base.to_owned()),
        Piece::Text(text) => HintPart::Text(text),
    };
    pieces(&text.show()).into_iter().map(part).collect()
}
