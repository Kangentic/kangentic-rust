//! The sidebar's groups of projects (`project-group-repository.ts`), in the global database.

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{Number, ProjectGroup, ProjectGroupCreateInput};
use rusqlite::Row;

use crate::error::{RepositoryError, Result, refused};
use crate::outside::GlobalDatabase;
use crate::sql::{all, at, column_of_all, first, from_row, number_positions, run};

pub struct ProjectGroupRepository<'a> {
    database: &'a dyn GlobalDatabase,
    stamps: &'a dyn Stamps,
}

fn read(row: &Row<'_>) -> rusqlite::Result<ProjectGroup> {
    from_row!(row => ProjectGroup { id, name, position, is_collapsed })
}

impl<'a> ProjectGroupRepository<'a> {
    #[must_use]
    pub fn new(database: &'a dyn GlobalDatabase, stamps: &'a dyn Stamps) -> Self {
        Self { database, stamps }
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list(&self) -> Result<Vec<ProjectGroup>> {
        let sql = "SELECT * FROM project_groups ORDER BY position ASC";
        Ok(all(self.database.connection()?, sql, [], read)?)
    }

    /// Makes a group after the last one.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn create(&self, input: &ProjectGroupCreateInput) -> Result<ProjectGroup> {
        let connection = self.database.connection()?;
        let id = self.stamps.new_id();
        let last: Option<Number> = first(
            connection,
            "SELECT MAX(position) FROM project_groups",
            [],
            |row| at(row, 0),
        )?
        .flatten();
        let position = last.map_or(Number::ZERO, |last| last + Number::new(1.0));
        run(
            connection,
            "INSERT INTO project_groups (id, name, position, is_collapsed) VALUES (?, ?, ?, 0)",
            (&id, &input.name, position.get()),
        )?;
        Ok(ProjectGroup {
            id,
            name: input.name.clone(),
            position,
            is_collapsed: false,
        })
    }

    /// Renames a group.
    ///
    /// # Errors
    /// When there is no such group, the database does not open, or `SQLite` fails.
    pub fn update(&self, id: &str, name: &str) -> Result<ProjectGroup> {
        let connection = self.database.connection()?;
        run(
            connection,
            "UPDATE project_groups SET name = ? WHERE id = ?",
            [name, id],
        )?;
        match first(
            connection,
            "SELECT * FROM project_groups WHERE id = ?",
            [id],
            read,
        )? {
            Some(group) => Ok(group),
            None => refused(format!("Project group not found: {id}")),
        }
    }

    /// Deletes a group. Its projects stay, in no group.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        write_transaction(self.database.connection()?, |connection| {
            run(
                connection,
                "UPDATE projects SET group_id = NULL WHERE group_id = ?",
                [id],
            )?;
            run(connection, "DELETE FROM project_groups WHERE id = ?", [id])?;
            let left = column_of_all(
                connection,
                "SELECT id FROM project_groups ORDER BY position ASC",
                [],
            )?;
            number_positions(connection, "project_groups", &left)?;
            Ok::<_, RepositoryError>(())
        })
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn reorder(&self, ids: &[String]) -> Result<()> {
        write_transaction(self.database.connection()?, |connection| {
            Ok(number_positions(connection, "project_groups", ids)?)
        })
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_collapsed(&self, id: &str, collapsed: bool) -> Result<()> {
        let sql = "UPDATE project_groups SET is_collapsed = ? WHERE id = ?";
        run(self.database.connection()?, sql, (collapsed, id))?;
        Ok(())
    }
}
