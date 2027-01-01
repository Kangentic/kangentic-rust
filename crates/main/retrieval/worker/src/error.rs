//! Why the worker could not do something, and the databases it does it in.

use kangentic_agent_core::transcripts::TranscriptError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::databases::OpenError;
use kangentic_db_repositories::RepositoryError;
use kangentic_remote_link::error::RemoteError;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use rusqlite::Connection;

use crate::graph::math::NoDimensions;

/// Why a request failed.
#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error(transparent)]
    Index(#[from] IndexError),
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    /// `projectClosedError`: the app deletes the project, so its database stays shut.
    #[error("Project {0} was closed for deletion")]
    ProjectClosed(String),
    /// A file could not be read, or what is in it.
    #[error(transparent)]
    Disk(#[from] std::io::Error),
    /// An agent's adapter failed.
    #[error(transparent)]
    Adapter(#[from] Caught),
    /// A file of a conversation did not answer.
    #[error(transparent)]
    Remote(#[from] RemoteError),
    #[error(transparent)]
    NoDimensions(#[from] NoDimensions),
    /// Something that was read is not what it should be.
    #[error("{0}")]
    Read(String),
    #[error("Unknown retrieval method: {0}")]
    UnknownMethod(String),
}

impl From<rusqlite::Error> for WorkerError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Index(error.into())
    }
}

impl From<TranscriptError> for WorkerError {
    fn from(error: TranscriptError) -> Self {
        match error {
            TranscriptError::Database(error) => error.into(),
            TranscriptError::Repository(error) => error.into(),
            TranscriptError::Disk(error) => error.into(),
            TranscriptError::Adapter(error) => error.into(),
        }
    }
}

/// The databases of the projects, for work that says why one does not open.
pub trait WorkerDatabases: ProjectDatabases {
    /// # Errors
    /// When the database does not open, or the app closed the project for good.
    fn open_or_fail(&self, project_id: &str) -> Result<Self::Database, WorkerError>;
}

/// Runs work whose errors are not the index's on a database.
pub(crate) fn on<T, Failure: Into<WorkerError>>(
    database: &impl IndexDatabase,
    work: impl FnOnce(&Connection) -> Result<T, Failure>,
) -> Result<T, WorkerError> {
    database
        .with(|connection| Ok(work(connection)))?
        .map_err(Into::into)
}
