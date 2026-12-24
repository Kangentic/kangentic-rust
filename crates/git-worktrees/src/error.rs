//! What can go wrong with a worktree.

use std::error::Error;

use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel,
};
use kangentic_git_core::GitError;
use kangentic_git_core::error::{GitDirectoryMissingError, PlainError};
use kangentic_git_core::git_worktree_report;
use kangentic_git_core::worktree_errors::{
    GitUserStateError, ProjectFolderMissingError, StaleWorktreeDirectoryError, WorktreeCopyLimitError,
    WorktreeSetupScriptError,
};

use crate::disk::DiskError;
use crate::rm_with_retry::WorktreeRemovalTimeoutError;

/// Any failure of this crate.
#[derive(Debug, Clone, thiserror::Error)]
pub enum WorktreeError {
    /// Git's.
    #[error(transparent)]
    Git(#[from] GitError),
    /// The disk's.
    #[error(transparent)]
    Disk(#[from] DiskError),
    /// The work was called off.
    #[error(transparent)]
    Aborted(#[from] AbortError),
    /// A folder could not be removed in the time it had.
    #[error(transparent)]
    RemovalTimeout(#[from] Box<WorktreeRemovalTimeoutError>),
    /// A folder from before is in the way.
    #[error(transparent)]
    StaleDirectory(#[from] StaleWorktreeDirectoryError),
    /// The Post-Worktree Script failed.
    #[error(transparent)]
    SetupScript(#[from] Box<WorktreeSetupScriptError>),
    /// The repository is in a state git refuses to work in.
    #[error(transparent)]
    UserState(#[from] GitUserStateError),
    /// The project's folder is gone.
    #[error(transparent)]
    ProjectFolderMissing(#[from] ProjectFolderMissingError),
    /// There is too much to copy.
    #[error(transparent)]
    CopyLimit(#[from] WorktreeCopyLimitError),
    /// Anything else.
    #[error(transparent)]
    Plain(#[from] PlainError),
}

impl From<GitDirectoryMissingError> for WorktreeError {
    fn from(error: GitDirectoryMissingError) -> Self {
        Self::Git(error.into())
    }
}

impl WorktreeError {
    /// `new Error(message)`
    pub(crate) fn plain(message: impl Into<String>) -> Self {
        Self::Plain(PlainError::new(message))
    }

    /// The error itself, which is what the original throws.
    #[must_use]
    pub fn inner(&self) -> &(dyn Error + 'static) {
        match self {
            Self::Git(error) => error,
            Self::Disk(error) => error,
            Self::Aborted(error) => error,
            Self::RemovalTimeout(error) => &**error,
            Self::StaleDirectory(error) => error,
            Self::SetupScript(error) => &**error,
            Self::UserState(error) => error,
            Self::ProjectFolderMissing(error) => error,
            Self::CopyLimit(error) => error,
            Self::Plain(error) => error,
        }
    }
}

/// An error as the reports read it, with what caused it.
#[must_use]
#[track_caller]
pub fn caught(error: &(dyn Error + 'static)) -> Caught {
    let error = error.downcast_ref().map_or(error, WorktreeError::inner);
    if let Some(error) = error.downcast_ref::<DiskError>() {
        let mut facts = git_worktree_report::caught(&error.node).facts().clone();
        facts.error.errno = Some(error.errno.into());
        facts.error.syscall = Some(error.syscall.to_owned());
        return Caught::new(facts, None);
    }
    if let Some(timeout) = error.downcast_ref::<WorktreeRemovalTimeoutError>() {
        let mut facts = git_worktree_report::caught(timeout).facts().clone();
        facts.error.name = Some(WorktreeRemovalTimeoutError::NAME.to_owned());
        return Caught::new(facts, timeout.cause.as_ref().map(|cause| caught(cause)));
    }
    git_worktree_report::caught(error)
}

/// Reports an error with tags of fixed words, never a path or a title. Whether it was a new failure.
#[track_caller]
pub(crate) fn report(
    reporter: &ChokepointReporter,
    error: &(dyn Error + 'static),
    tags: &[(&'static str, &'static str)],
    level: ReportLevel,
) -> bool {
    let tags = tags
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
    let details = ChokepointDetails {
        tags: tags.collect(),
        level,
        ..ChokepointDetails::default()
    };
    reporter.report(&caught(error), details)
}
