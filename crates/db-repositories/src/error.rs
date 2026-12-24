//! What a repository's method can fail with.

use kangentic_shared_types::Number;
use serde::Serialize;

use kangentic_database::{DatabaseError, OpenFailure, sqlite_message};

/// Why a read or a write did not happen. The text is the one the app shows.
#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
    /// The request was turned down on purpose: the original's `RefusalError`. It is never reported as a
    /// defect.
    #[error("{0}")]
    Refused(String),
    /// The original's plain `Error`, which is reported as a defect.
    #[error("{0}")]
    Failed(String),
    /// The workflow is not as the caller read it: the original's `StaleWorkflowRevisionError`.
    #[error("The workflow changed since it was read (now revision {current}).")]
    StaleWorkflowRevision { current: Number },
    /// `SQLite`'s own error, with its message alone.
    #[error("{}", sqlite_message(.0))]
    Sqlite(#[from] rusqlite::Error),
    /// The global database is not open and did not open.
    #[error(transparent)]
    Open(#[from] OpenFailure),
    /// The same, from a caller that opens it another way.
    #[error(transparent)]
    Database(#[from] DatabaseError),
    /// A file could not be read or written.
    #[error(transparent)]
    File(#[from] std::io::Error),
}

pub(crate) type Result<T> = std::result::Result<T, RepositoryError>;

pub(crate) fn as_json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(not_json)
}

/// The app's types always have a JSON form, so this is not reached.
pub(crate) fn not_json(error: serde_json::Error) -> RepositoryError {
    RepositoryError::Failed(error.to_string())
}

pub(crate) fn refused<T>(message: String) -> Result<T> {
    Err(RepositoryError::Refused(message))
}
