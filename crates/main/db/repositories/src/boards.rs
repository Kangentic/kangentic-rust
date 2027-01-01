//! A project's boards (`board-repository.ts` of 0.77.0).
//!
//! Every project has exactly one home board. Opening the database sees to that. `needs_write` is 1 while a
//! change of a board has not reached `kangentic.json`.

use std::collections::HashSet;

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{Number, ProjectBoard};
use rusqlite::Connection;

use crate::error::{RepositoryError, Result, refused};
use crate::sql::{Row, all, at, first, from_row, number_positions, run};

fn read(row: &Row<'_>) -> rusqlite::Result<ProjectBoard> {
    from_row!(row => ProjectBoard { id, name, position, is_home, created_at })
}

/// Notes that a column of another board than the home board was edited, so that the next write-back lists the
/// boards even in a file that does not yet. The home board's columns are in every file.
pub(crate) fn note_column_edited(connection: &Connection, column_id: &str) -> Result<()> {
    let sql = "UPDATE boards SET needs_write = 1 WHERE is_home = 0 AND id = (SELECT board_id FROM swimlanes WHERE id = ?)";
    run(connection, sql, [column_id])?;
    Ok(())
}

pub struct BoardRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> BoardRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Every board, in order.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self) -> Result<Vec<ProjectBoard>> {
        let sql = "SELECT * FROM boards ORDER BY position ASC, rowid ASC";
        Ok(all(self.connection, sql, [], read)?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<ProjectBoard>> {
        let sql = "SELECT * FROM boards WHERE id = ?";
        Ok(first(self.connection, sql, [id], read)?)
    }

    /// The board a column with no board of its own is on.
    ///
    /// # Errors
    /// When the project has none, or `SQLite` fails.
    pub fn home(&self) -> Result<ProjectBoard> {
        let sql = "SELECT * FROM boards WHERE is_home = 1";
        first(self.connection, sql, [], read)?
            .ok_or_else(|| RepositoryError::Failed("This project has no home board.".to_owned()))
    }

    /// Adds a board after the others.
    ///
    /// # Errors
    /// When the id is taken, or `SQLite` fails.
    pub fn create(&self, name: String, id: Option<String>) -> Result<ProjectBoard> {
        let sql = "SELECT COALESCE(MAX(position), -1) + 1 FROM boards";
        let position: Option<Number> = first(self.connection, sql, [], |row| at(row, 0))?;
        let board = ProjectBoard {
            id: id.unwrap_or_else(|| self.stamps.new_id()),
            name: Some(name),
            position: position.unwrap_or(Number::ZERO),
            is_home: false,
            created_at: self.stamps.now(),
        };
        let sql = "INSERT INTO boards (id, name, position, is_home, needs_write, created_at) VALUES (?, ?, ?, 0, 1, ?)";
        let values = (
            &board.id,
            &board.name,
            board.position.get(),
            &board.created_at,
        );
        run(self.connection, sql, values)?;
        Ok(board)
    }

    /// # Errors
    /// When there is no such board, or `SQLite` fails.
    pub fn rename(&self, id: &str, name: &str) -> Result<ProjectBoard> {
        let sql = "UPDATE boards SET name = ?, needs_write = 1 WHERE id = ?";
        run(self.connection, sql, [name, id])?;
        match self.get_by_id(id)? {
            Some(board) => Ok(board),
            None => refused(format!("Board {id} not found")),
        }
    }

    /// Puts the boards in the order of `ids`, which names every board once.
    ///
    /// # Errors
    /// When `ids` leaves a board out or names one twice, or `SQLite` fails.
    pub fn reorder(&self, ids: &[String]) -> Result<()> {
        let known: Vec<String> = self.list()?.into_iter().map(|board| board.id).collect();
        let named: HashSet<&String> = ids.iter().collect();
        if ids.len() != known.len() || known.iter().any(|id| !named.contains(id)) {
            return refused("The new order must list every board of the project once.".to_owned());
        }
        if known == ids {
            return Ok(());
        }
        write_transaction(self.connection, |connection| {
            number_positions(connection, "boards", ids)?;
            // The order is the team's too, and the home board is in every file.
            let sql = "UPDATE boards SET needs_write = 1 WHERE is_home = 1";
            run(connection, sql, [])?;
            Ok(())
        })
    }

    /// Makes a board the home board, in place of the one that is.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_home(&self, id: &str) -> Result<()> {
        write_transaction(self.connection, |connection| {
            for sql in [
                "UPDATE boards SET is_home = 0 WHERE is_home = 1 AND id <> ?",
                "UPDATE boards SET is_home = 1 WHERE id = ?",
            ] {
                run(connection, sql, [id])?;
            }
            Ok(())
        })
    }
}
