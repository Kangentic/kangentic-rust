//! A project's boards (`board-repository.ts` of 0.77.0).
//!
//! Every project has exactly one home board. Opening the database sees to that. `needs_write` is 1 while a
//! change of a board has not reached `kangentic.json`. `unwritten_team_columns` holds what the team's file
//! should say of a copied board until a file lists it.

use std::collections::HashSet;

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_domain::js::stringify;
use kangentic_shared_types::{Number, ProjectBoard};
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::error::{RepositoryError, Result, refused};
use crate::sql::{Row, all, at, column, column_of_all, first, from_row, number_positions, run};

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

/// Gives the tasks of plans that were saved and not started yet the new id of their board. A start refuses a
/// board that is gone.
fn move_saved_plans(connection: &Connection, from_id: &str, to_id: &str) -> Result<()> {
    let sql = "
        UPDATE workflows SET draft_json = (
          SELECT json_set(workflows.draft_json, '$.tasks', json_group_array(
            json(CASE WHEN json_extract(task.value, '$.board_id') = ?1 THEN json_set(task.value, '$.board_id', ?2) ELSE task.value END)
          ))
          FROM json_each(workflows.draft_json, '$.tasks') AS task
        )
        WHERE CASE WHEN json_valid(draft_json) THEN EXISTS (
          SELECT 1 FROM json_each(workflows.draft_json, '$.tasks') AS task WHERE json_extract(task.value, '$.board_id') = ?1
        ) ELSE 0 END";
    run(connection, sql, [from_id, to_id])?;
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

    /// Gives a board the id and the name that `kangentic.json` has for it. Its columns follow the id, and so do
    /// the plans that were saved for it.
    ///
    /// # Errors
    /// When another board has the id, or `SQLite` fails.
    pub fn take_file_identity(&self, current_id: &str, id: &str, name: &str) -> Result<()> {
        write_transaction(self.connection, |connection| {
            let sql = "UPDATE boards SET id = ?, name = ? WHERE id = ?";
            run(connection, sql, [id, name, current_id])?;
            if id != current_id {
                let sql = "UPDATE swimlanes SET board_id = ? WHERE board_id = ?";
                run(connection, sql, [id, current_id])?;
                move_saved_plans(connection, current_id, id)?;
            }
            Ok(())
        })
    }

    /// The boards with a change that never reached `kangentic.json`.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn ids_needing_write(&self) -> Result<Vec<String>> {
        let sql = "SELECT id FROM boards WHERE needs_write = 1";
        Ok(column_of_all(self.connection, sql, [])?)
    }

    /// Exactly these boards have a change that is still to be written.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_needing_write(&self, ids: &[String]) -> Result<()> {
        write_transaction(self.connection, |connection| {
            for board in self.list()? {
                let sql = "UPDATE boards SET needs_write = ? WHERE id = ?";
                run(connection, sql, (ids.contains(&board.id), &board.id))?;
            }
            Ok(())
        })
    }

    /// Keeps a copied board's columns as its team should have them until a `kangentic.json` lists the board.
    /// Until then nothing else says which of its settings are only this computer's: a column with a local entry
    /// and none of the team's reads as one that only this computer has.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_unwritten_team_columns(&self, id: &str, columns: &[Value]) -> Result<()> {
        let columns = stringify(&columns.into());
        let sql = "UPDATE boards SET unwritten_team_columns = ? WHERE id = ?";
        run(self.connection, sql, [&columns, id])?;
        Ok(())
    }

    /// Each board with such columns, as `boards` of the team's file would have it.
    ///
    /// # Errors
    /// When what is stored is no JSON, or `SQLite` fails.
    pub fn unwritten_team_sections(&self) -> Result<Vec<Map<String, Value>>> {
        let sql = "SELECT * FROM boards WHERE unwritten_team_columns IS NOT NULL";
        let rows: Vec<(ProjectBoard, String)> = all(self.connection, sql, [], |row| {
            Ok((read(row)?, column(row, "unwritten_team_columns")?))
        })?;
        let section = |(board, columns): (ProjectBoard, String)| {
            let columns: Value = serde_json::from_str(&columns)
                .map_err(|error| RepositoryError::Failed(error.to_string()))?;
            let mut section = Map::from_iter([("id".to_owned(), board.id.into())]);
            if let Some(name) = board.name {
                section.insert("name".to_owned(), name.into());
            }
            section.insert("columns".to_owned(), columns);
            Ok(section)
        };
        rows.into_iter().map(section).collect()
    }

    /// The boards that [`note_written`](Self::note_written) has something to clear for.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn ids_not_written(&self) -> Result<Vec<String>> {
        let sql =
            "SELECT id FROM boards WHERE needs_write = 1 OR unwritten_team_columns IS NOT NULL";
        Ok(column_of_all(self.connection, sql, [])?)
    }

    /// The changes of these boards reached the file.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn note_written(&self, ids: &[String]) -> Result<()> {
        write_transaction(self.connection, |connection| {
            for id in ids {
                let sql =
                    "UPDATE boards SET needs_write = 0, unwritten_team_columns = NULL WHERE id = ?";
                run(connection, sql, [id])?;
            }
            Ok(())
        })
    }

    /// Removes a board that has no columns left, and answers whether it did. One that still has any stays,
    /// because a column whose board is gone would join the home board.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_if_empty(&self, id: &str) -> Result<bool> {
        let sql = "DELETE FROM boards WHERE id = ?1 AND is_home = 0 AND NOT EXISTS (SELECT 1 FROM swimlanes WHERE board_id = ?1)";
        Ok(run(self.connection, sql, [id])? > 0)
    }
}
