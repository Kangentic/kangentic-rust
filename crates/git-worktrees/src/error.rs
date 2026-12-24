//! What can go wrong with a worktree.

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel,
};
use kangentic_git_core::GitError;
use kangentic_git_core::error::{Cause, GitDirectoryMissingError, PlainError};
use kangentic_git_core::git_worktree_report;
use kangentic_git_core::worktree_errors::{
    GitUserStateError, ProjectFolderMissingError, StaleWorktreeDirectoryError, WorktreeCopyLimitError,
    WorktreeSetupScriptError,
};
use tokio_util::sync::CancellationToken;

use crate::disk::DiskError;
use crate::git_queue::GitQueueClearedError;
use crate::remote_worktree::WorktreeNotOursError;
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
    /// The project closed while the work waited.
    #[error(transparent)]
    QueueCleared(#[from] GitQueueClearedError),
    /// The task's folder is not provably the task's.
    #[error(transparent)]
    NotOurs(#[from] WorktreeNotOursError),
    /// The work was called off while the Post-Worktree Script ran.
    #[error(transparent)]
    ScriptAborted(#[from] ScriptAbortedError),
    /// An error of what the app was asked, such as its settings or its tasks.
    #[error("{0}")]
    Outside(Cause),
    /// Anything else that another error caused.
    #[error(transparent)]
    Caused(#[from] CausedError),
    /// Anything else.
    #[error(transparent)]
    Plain(#[from] PlainError),
}

/// The end of a creation that was called off while its script ran. The original gives it the name of an abort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Worktree creation was aborted during the post-worktree script")]
pub struct ScriptAbortedError;

/// `new Error(message, { cause })`
#[derive(Debug, Clone)]
pub struct CausedError {
    message: String,
    cause: Cause,
}

impl fmt::Display for CausedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for CausedError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&*self.cause)
    }
}

/// `throwIfAborted(signal)`
pub(crate) fn throw_if_aborted(signal: Option<&CancellationToken>) -> Result<(), AbortError> {
    match signal {
        Some(signal) if signal.is_cancelled() => Err(AbortError),
        _ => Ok(()),
    }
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

    /// `new Error(message, { cause })`
    pub(crate) fn caused_by(message: impl Into<String>, cause: Self) -> Self {
        Self::Caused(CausedError {
            message: message.into(),
            cause: Arc::new(cause),
        })
    }

    /// `error.code ?? 'unknown'`, for one that comes from the disk or from a check before it.
    pub(crate) fn disk_code(&self) -> &str {
        match self {
            Self::Disk(error) => error.code(),
            _ => "unknown",
        }
    }

    /// Whether the work was called off, and so nothing went wrong.
    #[must_use]
    pub const fn is_abort(&self) -> bool {
        matches!(
            self,
            Self::Aborted(_) | Self::ScriptAborted(_) | Self::Git(GitError::Aborted(_))
        )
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
            Self::QueueCleared(error) => error,
            Self::NotOurs(error) => error,
            Self::ScriptAborted(error) => error,
            Self::Outside(error) => &**error,
            Self::Caused(error) => error,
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
    let mut facts = git_worktree_report::caught(error).facts().clone();
    if error.is::<WorktreeRemovalTimeoutError>() {
        facts.error.name = Some(WorktreeRemovalTimeoutError::NAME.to_owned());
    } else if error.is::<ScriptAbortedError>() {
        facts.error.name = Some("AbortError".to_owned());
    } else if error.is::<WorktreeNotOursError>() {
        facts.error.name = Some(WorktreeNotOursError::NAME.to_owned());
        facts.is_user_configuration = true;
    }
    Caught::new(facts, error.source().map(caught))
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
