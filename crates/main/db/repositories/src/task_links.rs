//! Which task waits for which (`task-link-repository.ts`), in the database of the workflow's home project.
//!
//! Either end can be a task of another project, so nothing here reads a task.

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::TaskLink;
use rusqlite::Connection;
use serde::Deserialize;

use crate::error::Result;
use crate::sql::{Row, all, column_of_all, first, from_row, run};

/// A link before it has an id and a time.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskLinkInput {
    pub workflow_id: String,
    pub blocker_project_id: String,
    pub blocker_task_id: String,
    pub blocked_project_id: String,
    pub blocked_task_id: String,
}

pub struct TaskLinkRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

fn read(row: &Row<'_>) -> rusqlite::Result<TaskLink> {
    from_row!(row => TaskLink {
        id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at
    })
}

impl<'a> TaskLinkRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_workflow(&self, workflow_id: &str) -> Result<Vec<TaskLink>> {
        let sql =
            "SELECT * FROM task_links WHERE workflow_id = ? ORDER BY created_at ASC, rowid ASC";
        Ok(all(self.connection, sql, [workflow_id], read)?)
    }

    /// What a task waits for.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_blockers_of(&self, blocked_task_id: &str) -> Result<Vec<TaskLink>> {
        let sql =
            "SELECT * FROM task_links WHERE blocked_task_id = ? ORDER BY created_at ASC, rowid ASC";
        Ok(all(self.connection, sql, [blocked_task_id], read)?)
    }

    /// What waits for a task.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_blocked_by(&self, blocker_task_id: &str) -> Result<Vec<TaskLink>> {
        let sql =
            "SELECT * FROM task_links WHERE blocker_task_id = ? ORDER BY created_at ASC, rowid ASC";
        Ok(all(self.connection, sql, [blocker_task_id], read)?)
    }

    /// Adds a link. A pair that is linked already keeps its link, which is returned.
    ///
    /// # Errors
    /// When the workflow is not there, or `SQLite` fails.
    pub fn insert(&self, input: TaskLinkInput) -> Result<TaskLink> {
        let existing = first(
            self.connection,
            "SELECT * FROM task_links WHERE blocker_task_id = ? AND blocked_task_id = ?",
            [&input.blocker_task_id, &input.blocked_task_id],
            read,
        )?;
        if let Some(existing) = existing {
            return Ok(existing);
        }
        let link = TaskLink {
            id: self.stamps.new_id(),
            workflow_id: input.workflow_id,
            blocker_project_id: input.blocker_project_id,
            blocker_task_id: input.blocker_task_id,
            blocked_project_id: input.blocked_project_id,
            blocked_task_id: input.blocked_task_id,
            created_at: self.stamps.now(),
        };
        run(
            self.connection,
            "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            [
                &link.id,
                &link.workflow_id,
                &link.blocker_project_id,
                &link.blocker_task_id,
                &link.blocked_project_id,
                &link.blocked_task_id,
                &link.created_at,
            ],
        )?;
        Ok(link)
    }

    /// Removes one link. True when there was one.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete(&self, blocker_task_id: &str, blocked_task_id: &str) -> Result<bool> {
        let sql = "DELETE FROM task_links WHERE blocker_task_id = ? AND blocked_task_id = ?";
        Ok(run(self.connection, sql, [blocker_task_id, blocked_task_id])? > 0)
    }

    /// Removes every link of a task, at either end. Answers how many.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_for_task(&self, task_id: &str) -> Result<usize> {
        let sql = "DELETE FROM task_links WHERE blocker_task_id = ? OR blocked_task_id = ?";
        Ok(run(self.connection, sql, [task_id, task_id])?)
    }

    /// Removes every link with an end in a deleted project. Answers the workflows that lost one.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_for_project(&self, project_id: &str) -> Result<Vec<String>> {
        write_transaction(self.connection, |connection| {
            let ends = [project_id, project_id];
            let workflow_ids = column_of_all(
                connection,
                "SELECT DISTINCT workflow_id FROM task_links WHERE blocker_project_id = ? OR blocked_project_id = ?",
                ends,
            )?;
            let sql =
                "DELETE FROM task_links WHERE blocker_project_id = ? OR blocked_project_id = ?";
            run(connection, sql, ends)?;
            Ok(workflow_ids)
        })
    }
}
