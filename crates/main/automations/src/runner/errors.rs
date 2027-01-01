//! `shared/automation-errors.ts`: why a row did not do its work.

use kangentic_agent_common::shared::abort_utils::AbortError;

use crate::app::Failure;
use crate::runner::abort::AbortReason;

/// Why an automation failed. The text is what its run shows.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AutomationError {
    /// `AutomationRetryableError`: another try may work.
    #[error("{message}")]
    Retryable {
        message: String,
        /// How long the server asked to wait.
        retry_after_seconds: Option<f64>,
    },
    /// `AutomationPermanentError`: the user's own script or server said no.
    #[error("{0}")]
    Permanent(String),
    /// `AutomationTimeoutError`
    #[error("{0}")]
    Timeout(String),
    /// A script whose task moved on. The original names it `AbortError`.
    #[error("The move was superseded before the script finished.")]
    Superseded,
    /// The wait for the next try was called off for a reason that is a text. The original names it `AbortError`.
    #[error("Aborted")]
    Aborted,
    /// The text that work was called off with, which the original throws as it is.
    #[error("{0}")]
    Thrown(String),
    /// The original's plain `Error`.
    #[error("{0}")]
    Other(String),
}

impl AutomationError {
    /// `error.name`. `None` for a thrown text, which is no error.
    #[must_use]
    pub const fn name(&self) -> Option<&'static str> {
        Some(match self {
            Self::Retryable { .. } => "AutomationRetryableError",
            Self::Permanent(_) => "AutomationPermanentError",
            Self::Timeout(_) => "AutomationTimeoutError",
            Self::Superseded | Self::Aborted => "AbortError",
            Self::Thrown(_) => return None,
            Self::Other(_) => "Error",
        })
    }

    pub(crate) fn retryable(message: String) -> Self {
        Self::Retryable {
            message,
            retry_after_seconds: None,
        }
    }
}

/// `getProjectDb` for a project that is not open.
pub(crate) fn database_not_open() -> Failure {
    "The project's database is not open.".into()
}

/// `throw signal.reason`
pub(crate) fn thrown(reason: AbortReason) -> Failure {
    match reason {
        AbortReason::Unspecified => AbortError.into(),
        AbortReason::Text(text) => AutomationError::Thrown(text.into_owned()).into(),
    }
}
