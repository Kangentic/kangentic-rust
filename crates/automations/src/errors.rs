//! `shared/automation-errors.ts`: why a row did not do its work.

use std::error::Error;

use kangentic_agent_common::shared::abort_utils::{AbortError, is_abort_error};

use crate::abort::AbortReason;
use crate::app::Failure;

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

/// `isAbortError(error)`, for the errors of this crate as well.
#[must_use]
pub fn is_abort(error: &(dyn Error + 'static)) -> bool {
    let own = error.downcast_ref::<AutomationError>();
    is_abort_error(error) || own.is_some_and(|error| error.name() == Some("AbortError"))
}

/// `throw signal.reason`
pub(crate) fn thrown(reason: AbortReason) -> Failure {
    match reason {
        AbortReason::Unspecified => AbortError.into(),
        AbortReason::Text(text) => AutomationError::Thrown(text.into_owned()).into(),
    }
}
