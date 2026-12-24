//! Why a tool could not answer.

use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_database::DatabaseError;
use kangentic_db_repositories::RepositoryError;
use kangentic_diagnostics::artifacts::ArtifactError;
use kangentic_mcp_server::ToolFailure;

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
        Self::new(&error.to_string())
    }
}

impl From<ToolFailure> for ToolError {
    /// Arguments that passed the tool's schema and still do not fit its own type.
    #[track_caller]
    fn from(failure: ToolFailure) -> Self {
        Self::type_error(failure.message())
    }
}
