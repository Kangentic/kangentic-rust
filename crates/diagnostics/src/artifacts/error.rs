//! Why something about an artifact or a Design agent did not happen.

use std::io;

use kangentic_analytics_push::analytics::caught::{Caught, Facts};
use kangentic_analytics_push::mobile_bridge::report::system_code;
use kangentic_database::{sqlite_code, sqlite_message};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_content::error_reporting::refusal::RefusalError;

/// The text is what the app shows. A clone is the same error, so several waiters can have it.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ArtifactError {
    /// The app says no, and tells the user why. This is no defect, and is never reported.
    #[error("{0}")]
    Refused(String),
    /// Something failed.
    #[error(transparent)]
    Failed(Caught),
}

impl ArtifactError {
    /// The error as a report reads it.
    #[must_use]
    pub fn caught(&self) -> Caught {
        match self {
            Self::Failed(error) => error.clone(),
            Self::Refused(message) => {
                let error = CaughtError {
                    name: Some(RefusalError::NAME.to_owned()),
                    message: message.clone(),
                    ..CaughtError::default()
                };
                let facts = Facts {
                    error,
                    is_user_configuration: true,
                    ..Facts::default()
                };
                Caught::new(facts, None)
            }
        }
    }
}

impl ArtifactError {
    /// A call to the file system that failed, with the name Node gives the call and the error.
    #[must_use]
    #[track_caller]
    pub fn of_call(error: &io::Error, syscall: &str) -> Self {
        let error = CaughtError {
            name: Some("Error".to_owned()),
            message: error.to_string(),
            code: system_code(error).map(|code| ErrorCode::Text(code.to_owned())),
            syscall: Some(syscall.to_owned()),
            ..CaughtError::default()
        };
        let facts = Facts {
            error,
            ..Facts::default()
        };
        Self::Failed(Caught::new(facts, None))
    }
}

impl From<Caught> for ArtifactError {
    /// A refusal of another part of the app stays one.
    fn from(error: Caught) -> Self {
        if error.facts().is_user_configuration {
            Self::Refused(error.to_string())
        } else {
            Self::Failed(error)
        }
    }
}

impl From<RepositoryError> for ArtifactError {
    #[track_caller]
    fn from(error: RepositoryError) -> Self {
        let named = |name: &str, code: Option<String>, message: String| {
            let error = CaughtError {
                name: Some(name.to_owned()),
                message,
                code: code.map(ErrorCode::Text),
                ..CaughtError::default()
            };
            let facts = Facts {
                error,
                ..Facts::default()
            };
            Self::Failed(Caught::new(facts, None))
        };
        match &error {
            RepositoryError::Refused(message) => Self::Refused(message.clone()),
            RepositoryError::StaleWorkflowRevision { .. } => {
                named("StaleWorkflowRevisionError", None, error.to_string())
            }
            RepositoryError::Sqlite(sqlite) => named(
                "SqliteError",
                sqlite_code(sqlite).map(Into::into),
                sqlite_message(sqlite),
            ),
            other => named("Error", None, other.to_string()),
        }
    }
}

impl From<RefusalError> for ArtifactError {
    fn from(error: RefusalError) -> Self {
        Self::Refused(error.to_string())
    }
}
