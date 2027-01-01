//! What other crates already do of what this one asks for: thin, with no decisions in it.

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_config::databases::{DatabaseConnection, Databases as AppDatabases, OpenError};
use kangentic_db_repositories::RepositoryError;
use kangentic_git_core::Git;
use kangentic_git_core::worktree::worktree_head::WorktreeWork;
use rusqlite::Connection;

use crate::WorkflowError;
use crate::app::{Database, Databases};
use crate::engine::engine_app::Fetches;
use crate::error::Result;
use crate::turn::turn_app::Branches;

fn held(connection: DatabaseConnection) -> Database {
    let handle = connection.handle();
    Database::new(connection, move || match handle.connection() {
        Ok(connection) => Ok(held(connection)),
        Err(_) => Err(WorkflowError::DatabaseClosed),
    })
}

fn not_open(error: OpenError) -> WorkflowError {
    RepositoryError::from(error).into()
}

impl Databases for AppDatabases {
    fn get(&self, project_id: &str) -> Result<Database> {
        self.project(project_id).map(held).map_err(not_open)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>> {
        let existing = self.existing_project(project_id).map_err(not_open)?;
        Ok(existing.map(held))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        self.open_project(project_id).map(held)
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<()>,
    ) -> Result<()> {
        self.peek_project(project_id, read)
            .map(Option::unwrap_or_default)
    }
}

impl Branches for Git {
    fn work<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<WorktreeWork>> {
        self.read_worktree_work(worktree_path, base_branch)
            .boxed_local()
    }
}

impl Fetches for Git {
    fn forget_recent(&self, project_path: &str) {
        self.forget_recent_fetches(project_path);
    }
}
