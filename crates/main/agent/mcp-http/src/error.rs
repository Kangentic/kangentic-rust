//! Why a tool could not answer.

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_app_traits::PartError;
use kangentic_database::DatabaseError;
use kangentic_db_repositories::RepositoryError;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_worktrees::state::search_core::SearchError;
use kangentic_mcp_server::ToolFailure;
use kangentic_retrieval_index::worker::calls::CallError;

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
        PartError::Refused(message).into()
    }

    /// Whether the app said no, so that the text is an answer and no failure.
    #[must_use]
    pub(crate) fn is_refusal(&self) -> bool {
        self.caught().error().name.as_deref() == Some(RefusalError::NAME)
    }

    #[must_use]
    pub const fn caught(&self) -> &Caught {
        &self.0
    }
}

impl From<PartError> for ToolError {
    #[track_caller]
    fn from(error: PartError) -> Self {
        Self(error.caught())
    }
}

impl From<RepositoryError> for ToolError {
    #[track_caller]
    fn from(error: RepositoryError) -> Self {
        PartError::from(error).into()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What a tool answers when something under it fails is the words of that failure, as the original's
    /// thrown error reads.
    #[test]
    fn keeps_the_words_of_the_failure_under_it() {
        let busy = || {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(5),
                Some("database is locked".to_owned()),
            )
        };
        let words = |error: ToolError| error.to_string();
        assert_eq!(
            words(DatabaseError::Sqlite(busy()).into()),
            "database is locked"
        );
        assert_eq!(
            words(SearchError::Read(busy()).into()),
            "database is locked"
        );
        let unopened = kangentic_config::databases::OpenError::Initialize("no such table".into());
        assert_eq!(words(SearchError::Open(unopened).into()), "no such table");
        let linked = DatabaseError::Link {
            path: "projects".into(),
        };
        let expected = linked.to_string();
        assert_eq!(words(linked.into()), expected);
        let misfit = ToolFailure::new("expected a number");
        assert_eq!(words(misfit.into()), "expected a number");
    }
}
