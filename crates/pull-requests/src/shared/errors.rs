//! `pr-errors.ts`: why a platform gave no answer.

use std::io;
use std::sync::Arc;

use kangentic_boards_github_linear::error::BoardError;

/// A lookup or a request that failed.
#[derive(Debug, Clone, thiserror::Error)]
pub enum PrError {
    /// `PRResolverUnavailableError`: nobody can be asked, now or on the next try.
    #[error("{0}")]
    Unavailable(String),
    /// `PRSignInRequiredError`: the user has to sign in first. It counts as unavailable too.
    #[error("Connect {host} in Backlog > Import Tasks.")]
    SignInRequired {
        /// The server to sign in to.
        host: String,
    },
    /// `PRResolverTransientError`: the next try may work.
    #[error("{0}")]
    Transient(String),
    /// `PRCreateError`: the platform said no to a new pull request.
    #[error("The platform refused to create the pull request")]
    CreateRefused {
        /// What it said.
        output: String,
    },
    /// Anything else, as the platform's client reported it.
    #[error(transparent)]
    Board(BoardError),
    /// The file with the description could not be written.
    #[error(transparent)]
    File(Arc<io::Error>),
}

impl PrError {
    /// Whether it is a `PRResolverUnavailableError`, which a missing sign-in is too.
    #[must_use]
    pub const fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable(_) | Self::SignInRequired { .. })
    }

    /// Whether it is a `PRResolverTransientError`.
    #[must_use]
    pub const fn is_transient(&self) -> bool {
        matches!(self, Self::Transient(_))
    }

    /// `error.name`
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Unavailable(_) => "PRResolverUnavailableError",
            Self::SignInRequired { .. } => "PRSignInRequiredError",
            Self::Transient(_) => "PRResolverTransientError",
            Self::CreateRefused { .. } => "PRCreateError",
            Self::Board(error) => error.name(),
            Self::File(_) => "Error",
        }
    }
}

/// What the clients of the board crates fail with. A provider's class has its counterpart here.
impl From<BoardError> for PrError {
    fn from(error: BoardError) -> Self {
        match error {
            BoardError::CliUnavailable { message, .. } => Self::Unavailable(message),
            BoardError::CliTransient { message, .. } => Self::Transient(message),
            BoardError::PullRequestRefused { output } => Self::CreateRefused { output },
            other => Self::Board(other),
        }
    }
}

impl From<io::Error> for PrError {
    fn from(error: io::Error) -> Self {
        Self::File(Arc::new(error))
    }
}
