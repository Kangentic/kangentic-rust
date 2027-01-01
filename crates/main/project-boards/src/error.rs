//! Why a board was not made or changed.

use kangentic_app_traits::PartError;
use kangentic_config::config::{BoardCopyError, BoardFileError};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_domain::project_boards::board_name_taken_message;

/// The text is the one the user and an agent read, and it is always English.
#[derive(Debug, thiserror::Error)]
pub enum ProjectBoardError {
    #[error("Project {0} not found")]
    ProjectGone(String),
    #[error("This board no longer exists.")]
    BoardGone,
    #[error("A board needs a name.")]
    NoName,
    /// Another board has the name. It stands here as that board writes it.
    #[error("{}", board_name_taken_message(.0).english())]
    NameTaken(String),
    /// The project could not be looked up.
    #[error(transparent)]
    Project(#[from] PartError),
    /// A file of the board could not be read, or does not take the change.
    #[error(transparent)]
    File(#[from] BoardFileError),
    #[error(transparent)]
    Database(#[from] RepositoryError),
    /// The work panicked, or the app quits.
    #[error("The work with the board's files ended without an answer.")]
    NotDone,
}

impl ProjectBoardError {
    /// Whether the request was turned down on purpose by this crate. That is no defect, and it is never reported.
    #[must_use]
    pub const fn is_refusal(&self) -> bool {
        matches!(
            self,
            Self::ProjectGone(_) | Self::BoardGone | Self::NoName | Self::NameTaken(_)
        )
    }
}

impl From<rusqlite::Error> for ProjectBoardError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

impl From<BoardCopyError> for ProjectBoardError {
    fn from(error: BoardCopyError) -> Self {
        match error {
            BoardCopyError::File(error) => Self::File(error),
            BoardCopyError::Database(error) => Self::Database(error),
        }
    }
}
