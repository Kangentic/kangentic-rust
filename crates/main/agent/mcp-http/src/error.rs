//! Why a tool could not answer.

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_database::DatabaseError;
use kangentic_db_repositories::RepositoryError;
use kangentic_git_worktrees::search_core::SearchError;
use kangentic_mcp_server::ToolFailure;
use kangentic_retrieval_index::calls::CallError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};

/// Something a tool needed failed. The agent reads the text, and the first of its kind is reported.
///
/// An answer that says no is a [`ToolResult`](kangentic_mcp_server::ToolResult), not one of these.
#[derive(Debug, Clone, thiserror::Error)]
#[error(transparent)]
pub struct ToolError(#[from] pub Caught);

impl ToolError {
    /// An error of the class `Error`.
    #[must_use]
    #[track_caller]
    pub fn new(message: &str) -> Self {
        Self(Caught::named("Error", message))
    }

    /// An error of the class `TypeError`.
    #[must_use]
    #[track_caller]
    pub(crate) fn type_error(message: &str) -> Self {
        Self(Caught::named("TypeError", message))
    }

    /// A `RefusalError`: the app says no and why, which is no defect and is never reported.
    #[must_use]
    #[track_caller]
    pub fn refused(message: String) -> Self {
        ArtifactError::Refused(message).into()
    }

    #[must_use]
    pub const fn caught(&self) -> &Caught {
        &self.0
    }
}

impl From<ArtifactError> for ToolError {
    #[track_caller]
    fn from(error: ArtifactError) -> Self {
        Self(error.caught())
    }
}

impl From<RepositoryError> for ToolError {
    #[track_caller]
    fn from(error: RepositoryError) -> Self {
        ArtifactError::from(error).into()
    }
}

impl From<DatabaseError> for ToolError {
    #[track_caller]
    fn from(error: DatabaseError) -> Self {
        match error {
            DatabaseError::Sqlite(error) => RepositoryError::from(error).into(),
            other => Self::new(&other.to_string()),
        }
    }
}

impl From<SearchError> for ToolError {
    #[track_caller]
    fn from(error: SearchError) -> Self {
        match error {
            SearchError::Open(error) => RepositoryError::from(error).into(),
            SearchError::Read(error) => RepositoryError::from(error).into(),
        }
    }
}

impl From<CallError> for ToolError {
    /// The app makes the search worker's error again, with its class and its code.
    #[track_caller]
    fn from(error: CallError) -> Self {
        let CallError::Failed(failure) = error else {
            return Self(Caught::named(
                "RetrievalUnavailableError",
                &error.to_string(),
            ));
        };
        let error = CaughtError {
            name: Some(failure.name.unwrap_or_else(|| "Error".to_owned())),
            message: failure.message,
            code: failure.code.map(ErrorCode::Text),
            ..CaughtError::default()
        };
        let facts = Facts {
            error,
            ..Facts::default()
        };
        Self(Caught::new(facts, None))
    }
}

impl From<ToolFailure> for ToolError {
    /// Arguments that passed the tool's schema and still do not fit its own type.
    #[track_caller]
    fn from(failure: ToolFailure) -> Self {
        Self::type_error(failure.message())
    }
}
