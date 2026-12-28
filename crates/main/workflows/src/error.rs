//! What a workflow call can fail with.

use std::error::Error;
use std::rc::Rc;

use kangentic_database::{DatabaseError, sqlite_code};
use kangentic_db_repositories::RepositoryError;

/// Why a call did not do what it was asked. The text is the one the app shows.
#[derive(Debug, thiserror::Error)]
pub enum WorkflowError {
    /// What was asked for cannot be done: the original's `WorkflowRequestError`.
    #[error("{0}")]
    Request(String),
    /// The original's `RefusalError`, which is never reported as a defect.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Repository(RepositoryError),
    /// A project's database did not open.
    #[error(transparent)]
    Database(#[from] DatabaseError),
    /// `isClosedConnectionError`: the app has closed the database, on its way out.
    #[error("The database connection is not open")]
    DatabaseClosed,
    /// Two callers wait for one start, and both hear why it failed.
    #[error("{0}")]
    Shared(Rc<WorkflowError>),
    /// A start sent tasks back to To Do and then failed.
    #[error("{cause} Already reset to To Do: {done}.")]
    PartlyReset {
        cause: Box<WorkflowError>,
        done: String,
    },
    /// Another part of the app failed.
    #[error("{0}")]
    App(Box<dyn Error>),
}

pub(crate) type Result<T> = std::result::Result<T, WorkflowError>;

impl WorkflowError {
    pub(crate) fn request(message: impl Into<String>) -> Self {
        Self::Request(message.into())
    }

    /// `isClosedConnectionError`
    #[must_use]
    pub fn is_closed_connection(&self) -> bool {
        match self {
            Self::DatabaseClosed => true,
            Self::Shared(error) => error.is_closed_connection(),
            _ => false,
        }
    }

    /// `isSqliteError`: `SQLite` failed, and not the app.
    #[must_use]
    pub fn is_sqlite(&self) -> bool {
        match self {
            Self::Repository(RepositoryError::Sqlite(error)) => sqlite_code(error).is_some(),
            Self::Repository(RepositoryError::Open(failure)) => failure.error.code().is_some(),
            Self::Database(error) => error.code().is_some(),
            Self::Shared(error) => error.is_sqlite(),
            _ => false,
        }
    }
}

impl From<RepositoryError> for WorkflowError {
    fn from(error: RepositoryError) -> Self {
        match error {
            RepositoryError::Refused(message) => Self::Refused(message),
            other => Self::Repository(other),
        }
    }
}

impl From<rusqlite::Error> for WorkflowError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Repository(error.into())
    }
}
