//! The app's own database for one piece of work.

use std::sync::Arc;

use kangentic_db_repositories::{GlobalDatabase, RepositoryError};
use rusqlite::Connection;

use super::Databases;

/// What is done with the app's own database.
pub type GlobalWork<'a> = &'a mut dyn FnMut(&dyn GlobalDatabase) -> Result<(), RepositoryError>;

/// Lends the app's own database for one piece of work. Who kept it would keep every other thread out of all of them.
pub trait LentGlobal {
    /// # Errors
    /// What `work` fails with.
    fn lend(&self, work: GlobalWork<'_>) -> Result<(), RepositoryError>;
}

impl LentGlobal for Arc<Databases> {
    fn lend(&self, work: GlobalWork<'_>) -> Result<(), RepositoryError> {
        work(&self.global_when_needed())
    }
}

impl LentGlobal for Connection {
    fn lend(&self, work: GlobalWork<'_>) -> Result<(), RepositoryError> {
        work(self)
    }
}
