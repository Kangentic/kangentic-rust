//! What can go wrong with git. Each error class of the original is a type of its own, and [`GitError`] is any
//! of them.

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::abort_utils::AbortError;

use crate::process::git_client::{GitNotOnPathError, GitRunError};
use crate::process::git_command_error::GitCommandError;
use crate::process::remote_git::RemoteGitUnavailableError;
use crate::process::spawn_with_abort::SpawnFailure;

/// `error.cause`
pub type Cause = Arc<dyn Error + Send + Sync>;

/// `error.cause` as `Error::source` gives it. The `Arc` around it would hide which error it is.
pub(crate) fn source_of(cause: Option<&Cause>) -> Option<&(dyn Error + 'static)> {
    cause.map(|cause| &**cause as &(dyn Error + 'static))
}

/// Any failure of this crate.
#[derive(Debug, Clone, thiserror::Error)]
pub enum GitError {
    /// Git ran, and refused.
    #[error(transparent)]
    Command(#[from] GitCommandError),
    /// The folder is not there.
    #[error(transparent)]
    DirectoryMissing(#[from] GitDirectoryMissingError),
    /// There is no git.
    #[error(transparent)]
    NotOnPath(#[from] GitNotOnPathError),
    /// Git did not run to its end.
    #[error(transparent)]
    Run(#[from] GitRunError),
    /// A run with a time limit failed.
    #[error(transparent)]
    Spawn(Box<SpawnFailure>),
    /// The other computer cannot be reached.
    #[error(transparent)]
    RemoteUnavailable(#[from] RemoteGitUnavailableError),
    /// The caller called it off.
    #[error(transparent)]
    Aborted(#[from] AbortError),
    /// Anything else.
    #[error(transparent)]
    Plain(#[from] PlainError),
}

impl From<SpawnFailure> for GitError {
    fn from(error: SpawnFailure) -> Self {
        Self::Spawn(Box::new(error))
    }
}

/// `new Error(message)`
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PlainError(String);

impl PlainError {
    /// One that says this.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl GitError {
    /// The error itself, which is what the original throws.
    fn inner(&self) -> &(dyn Error + 'static) {
        match self {
            Self::Command(error) => error,
            Self::DirectoryMissing(error) => error,
            Self::NotOnPath(error) => error,
            Self::Run(error) => error,
            Self::Spawn(error) => &**error,
            Self::RemoteUnavailable(error) => error,
            Self::Aborted(error) => error,
            Self::Plain(error) => error,
        }
    }
}

/// The error a [`GitError`] holds, or the error itself.
pub(crate) fn peel<'error>(error: &'error (dyn Error + 'static)) -> &'error (dyn Error + 'static) {
    error
        .downcast_ref::<GitError>()
        .map_or(error, GitError::inner)
}

/// `error instanceof T ? error : null`
pub(crate) fn as_a<'error, T: Error + 'static>(
    error: &'error (dyn Error + 'static),
) -> Option<&'error T> {
    peel(error).downcast_ref()
}

/// An error, what caused it, what caused that, and so on.
pub(crate) fn chain<'error>(
    error: &'error (dyn Error + 'static),
) -> impl Iterator<Item = &'error (dyn Error + 'static)> {
    std::iter::successors(Some(peel(error)), |link: &&'error (dyn Error + 'static)| {
        let link: &'error (dyn Error + 'static) = *link;
        link.source().map(peel)
    })
}

/// The folder git should run in does not exist, or is a file. The original kept the message of a library it
/// no longer uses, because people search for it.
#[derive(Debug, Clone, Default)]
pub struct GitDirectoryMissingError {
    /// What the look at the folder failed with. `None` when something else is there.
    pub cause: Option<NodeError>,
}

impl GitDirectoryMissingError {
    /// `error.name`
    pub const NAME: &'static str = "GitDirectoryMissingError";
}

impl fmt::Display for GitDirectoryMissingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Cannot use simple-git on a directory that does not exist")
    }
}

impl Error for GitDirectoryMissingError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_ref().map(|cause| cause as _)
    }
}
