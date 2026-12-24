//! `src/shared/error-reporting/refusal.ts`: the app says no, and tells the user why. That is no defect.

use std::error::Error;

use thiserror::Error;

type Cause = Box<dyn Error + Send + Sync>;

/// A refusal in words the user reads.
#[derive(Debug, Error)]
#[error("{message}")]
pub struct RefusalError {
    message: String,
    #[source]
    cause: Option<Cause>,
}

impl RefusalError {
    /// The name the original's class has, in a report and across IPC.
    pub const NAME: &'static str = "RefusalError";

    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cause: None,
        }
    }

    /// A refusal that keeps the error it answers.
    #[must_use]
    pub fn with_cause(message: impl Into<String>, cause: impl Into<Cause>) -> Self {
        Self {
            message: message.into(),
            cause: Some(cause.into()),
        }
    }
}

/// A board that no longer takes the saved sign-in.
#[derive(Debug, Error)]
#[error(transparent)]
pub struct SignInRefusedError(RefusalError);

impl SignInRefusedError {
    /// The name the original's class has. The screens know the error by it.
    pub const NAME: &'static str = "SignInRefusedError";

    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(RefusalError::new(message))
    }

    /// A refusal that keeps the error it answers.
    #[must_use]
    pub fn with_cause(message: impl Into<String>, cause: impl Into<Cause>) -> Self {
        Self(RefusalError::with_cause(message, cause))
    }
}

/// Whether the error is a refusal, a refused sign-in included.
#[must_use]
pub fn is_refusal(error: &(dyn Error + 'static)) -> bool {
    error.is::<RefusalError>() || error.is::<SignInRefusedError>()
}
