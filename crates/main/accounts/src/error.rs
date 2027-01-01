//! Why something asked of the accounts failed.

use std::io;

use kangentic_agent_launch::accounts::AnyError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::RepositoryError;

use crate::homes::folder::FolderError;

/// Each has the text of what failed, as the original throws that on. [`caught_of`](crate::report::caught_of) reads its
/// name and code.
#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    #[error(transparent)]
    Rows(#[from] RepositoryError),
    /// The host did not hand its accounts over.
    #[error("The accounts were not handed over")]
    NoRows,
    #[error(transparent)]
    Folder(#[from] FolderError),
    /// The folder of a new account could not be made.
    #[error(transparent)]
    Disk(#[from] io::Error),
    /// A check turn, whose failure all who wait for it share.
    #[error(transparent)]
    PlanCheck(#[from] Caught),
    /// An adapter or another part of the app failed.
    #[error("{0}")]
    Outside(#[from] AnyError),
}
