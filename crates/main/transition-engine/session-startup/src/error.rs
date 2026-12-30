//! What can stop a start.

use std::io;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::user_configuration_error::UserConfigurationError;

use kangentic_accounts::report::caught_of;

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error(transparent)]
    Rows(#[from] RepositoryError),
    #[error(transparent)]
    Configuration(#[from] UserConfigurationError),
    /// The folder of the session cannot be made.
    #[error(transparent)]
    SessionFolder(io::Error),
    /// Something the app was asked for failed.
    #[error(transparent)]
    Outside(#[from] Caught),
}

impl StartupError {
    /// The error as a report reads it.
    #[must_use]
    pub fn caught(&self) -> Caught {
        match self {
            Self::Rows(error) => caught_of(error),
            // A refusal the user can do something about, which no report sends.
            Self::Configuration(error) => Caught::new(
                Facts {
                    error: CaughtError {
                        name: Some(UserConfigurationError::NAME.to_owned()),
                        message: error.to_string(),
                        ..CaughtError::default()
                    },
                    is_user_configuration: true,
                    ..Facts::default()
                },
                None,
            ),
            Self::SessionFolder(error) => caught_of(error),
            Self::Outside(error) => error.clone(),
        }
    }

    /// Whether the session was ended while it started.
    pub(super) fn is_abort(&self) -> bool {
        matches!(self, Self::Outside(error) if error.error().name.as_deref() == Some("AbortError"))
    }
}
