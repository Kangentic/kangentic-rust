//! Why a task that asked for a worktree could not have one.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::StringEnum;

use crate::text_enum::text_enum;

text_enum! {
    /// A `WorktreeSkipReason` that is a refusal, which is every one but a missing worktree.
    pub enum WorktreeRefusalReason {
        Disabled = "disabled",
        NotARepo = "not-a-repo",
        NestedWorktree = "nested-worktree",
        NoCommits = "no-commits",
        RemoteAgent = "remote-agent",
    }
}

impl WorktreeRefusalReason {
    #[must_use]
    pub const fn message(self) -> Message {
        match self {
            Self::Disabled => msg!("Worktrees are turned off for this project."),
            Self::NotARepo => msg!("The project folder is not a git repository."),
            Self::NestedWorktree => msg!("The project folder is already a git worktree."),
            Self::NoCommits => msg!("The repository has no commits to branch from yet."),
            Self::RemoteAgent => msg!("This task's agent runs on a remote server."),
        }
    }

    /// The reason a message in English gives.
    #[must_use]
    pub fn from_english(message: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|reason| reason.message().english() == message)
    }
}
