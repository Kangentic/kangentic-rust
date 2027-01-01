//! What a copy of a board needs of the files: its columns as the team has them, and this computer's own settings of them.
//!
//! A value that one person set for themselves must not reach the team's file with the copy.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use kangentic_db_repositories::{BoardRepository, RepositoryError};
use kangentic_i18n::Text;
use kangentic_shared_types::ProjectBoard;
use serde_json::{Value, json};

use super::{BoardConfigManager, BoardFile, Turn};
use crate::config::Values;
use crate::config::board::apply::ApplyContext;
use crate::config::board::columns::StoredBoards;
use crate::config::board::file::BoardFileError;
use crate::config::board::import_columns::import_board_columns;
use crate::config::board::json::{is_truthy, list, text};
use crate::config::board::merge::local_entries_of;
use crate::config::board::sections::with_unwritten_team_boards;
use crate::config::board::split::{TeamBoardColumns, read_team_board_columns};

/// Why a board could not be copied.
#[derive(Debug, thiserror::Error)]
pub enum BoardCopyError {
    #[error(transparent)]
    File(#[from] BoardFileError),
    #[error(transparent)]
    Database(#[from] RepositoryError),
}

/// A column of a board that is copied, and the id of its copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedColumn {
    pub source_id: String,
    pub source_name: String,
    pub id: String,
}

impl BoardConfigManager {
    /// Whether the team's file can be read. One that a newer version wrote can.
    ///
    /// # Errors
    /// When it cannot be read.
    pub fn assert_team_file_readable(&self, project: &Path) -> Result<(), BoardFileError> {
        let (answer, _) = self.change(Some(project), |turn| {
            turn.assert_team_file_readable(project)
        });
        answer
    }

    /// A board's columns as its team has them, without this computer's own settings.
    ///
    /// # Errors
    /// When a file cannot be read, the local one has a change that is not on the board yet, or the database fails.
    pub fn team_columns_of_board(
        &self,
        project_id: &str,
        project: &Path,
        board: &ProjectBoard,
    ) -> Result<TeamBoardColumns, BoardCopyError> {
        let (answer, _) = self.change(Some(project), |turn| {
            turn.team_columns_of_board(project_id, project, board)
        });
        answer
    }

    /// Whether [`Self::copy_local_columns`] could run, before anything is changed.
    ///
    /// # Errors
    /// When the local file cannot be read, or has a change that is not on the board yet.
    pub fn assert_local_columns_copyable(
        &self,
        project_id: &str,
        project: &Path,
    ) -> Result<(), BoardFileError> {
        let (answer, _) = self.change(Some(project), |turn| {
            turn.applied_local_file(project_id, project, "copyLocalColumns")
        });
        answer.map(drop)
    }

    /// Gives a copied board its own copy of each setting that only this computer has for the source. Without it the next
    /// write-back finds no local entry of the new columns, and saves those values to the team's file.
    ///
    /// Call it inside the transaction that makes the board, as its last step, and roll that back on an error. So the
    /// databases are held while the file is written.
    ///
    /// # Errors
    /// When the local file cannot be read or written, has a change that is not on the board yet, or the database fails.
    pub fn copy_local_columns(
        &self,
        project_id: &str,
        project: &Path,
        source: &ProjectBoard,
        copied_board_id: &str,
        columns: &[CopiedColumn],
    ) -> Result<(), BoardCopyError> {
        let (answer, failed) = self.change(Some(project), |turn| {
            turn.copy_local_columns(project_id, project, source, copied_board_id, columns)
        });
        answer?;
        failed.map_or(Ok(()), |error| Err(error.into()))
    }

    /// The columns of a board as [`Self::import_board_columns`] takes them, each with a new id, and which column each one
    /// came from. This computer's own settings are among them, so they are for a copy in the same project.
    ///
    /// # Errors
    /// When the database fails.
    pub fn copy_of_columns(
        &self,
        project_id: &str,
        board_id: &str,
    ) -> Result<(Vec<CopiedColumn>, Vec<Values>), RepositoryError> {
        self.inner.turn(|turn| {
            let outside = &turn.inner.outside;
            let connection = outside.databases.project(project_id)?;
            let stamps = outside.databases.stamps();
            let levels = turn.priority_levels(project_id);
            let stored = StoredBoards::read(&connection, stamps, &*outside.log, levels)?;
            let board = stored.board(board_id);
            let name_of = |id: &str| board.lane(id).map(|lane| lane.name.clone());
            let copies = board.lanes.iter().map(|lane| {
                let id = stamps.new_id();
                let mut column = board.column(lane, None, name_of);
                column.insert("id".to_owned(), id.as_str().into());
                let copied = CopiedColumn {
                    source_id: lane.id.clone(),
                    source_name: lane.name.clone(),
                    id,
                };
                (copied, column)
            });
            Ok(copies.unzip())
        })
    }

    /// Fills a new, empty board with columns that are written the way the team's file writes them. The answer is what
    /// could not be carried over, in English.
    ///
    /// # Errors
    /// When the database fails.
    pub fn import_board_columns(
        &self,
        project_id: &str,
        board_id: &str,
        columns: &[Values],
    ) -> Result<Vec<String>, RepositoryError> {
        self.inner.turn(|turn| {
            let outside = &turn.inner.outside;
            let connection = outside.databases.project(project_id)?;
            let context = ApplyContext {
                connection: &connection,
                stamps: outside.databases.stamps(),
                log: &*outside.log,
                priority_levels: &turn.priority_levels(project_id),
                translate: Text::english,
                unique_name: &*outside.unique_name,
            };
            import_board_columns(&context, board_id, columns)
        })
    }
}

impl Turn<'_> {
    fn assert_team_file_readable(&mut self, project: &Path) -> Result<(), BoardFileError> {
        let problem = self.read_problem(project, BoardFile::Team);
        match problem.filter(|problem| !problem.is_newer_format()) {
            Some(problem) => Err(problem.refusal(BoardFile::Team)),
            None => Ok(()),
        }
    }

    /// The local file, for a copy that has to tell this computer's own settings from the team's. Refused while it has a
    /// change that the database has not, because the copy would then put a personal value in the team's file.
    fn applied_local_file(
        &mut self,
        project_id: &str,
        project: &Path,
        operation: &str,
    ) -> Result<Option<Arc<Values>>, BoardFileError> {
        if self.inner.outside.is_ephemeral {
            return Ok(None);
        }
        // What is known of the open project's files is as old as the watcher, which is behind an edit.
        if self.is_open(project_id) {
            self.forget_files();
        }
        self.check_writable(project, BoardFile::Local, operation)?;
        let local = self.load_local(project);
        if self.is_local_applied(project_id, local.as_deref()) {
            Ok(local)
        } else {
            Err(BoardFileError::local_not_applied())
        }
    }

    fn team_columns_of_board(
        &mut self,
        project_id: &str,
        project: &Path,
        board: &ProjectBoard,
    ) -> Result<TeamBoardColumns, BoardCopyError> {
        self.assert_team_file_readable(project)?;
        let team = self.load_team(project);
        let local = self.applied_local_file(project_id, project, "teamColumnsOfBoard")?;
        let outside = &self.inner.outside;
        let stamps = outside.databases.stamps();
        let connection = outside
            .databases
            .project(project_id)
            .map_err(RepositoryError::from)?;
        let unwritten = BoardRepository::new(&connection, stamps).unwritten_team_sections()?;
        let team = team.map(|team| with_unwritten_team_boards(&team, unwritten));
        let levels = self.priority_levels(project_id);
        let stored = StoredBoards::read(&connection, stamps, &*outside.log, levels)?;
        Ok(read_team_board_columns(
            &stored,
            board,
            team.as_ref(),
            local.as_deref(),
        ))
    }

    fn copy_local_columns(
        &mut self,
        project_id: &str,
        project: &Path,
        source: &ProjectBoard,
        copied_board_id: &str,
        columns: &[CopiedColumn],
    ) -> Result<(), BoardCopyError> {
        let local = self.applied_local_file(project_id, project, "copyLocalColumns")?;
        let Some(local) = local else {
            return Ok(());
        };
        let copied = copied_entries(&local, source, columns);
        if copied.is_empty() {
            return Ok(());
        }
        // The team's file does not list the copy yet. Until it does, this is what its columns have there.
        let new_ids = columns
            .iter()
            .map(|column| (column.source_id.as_str(), column.id.as_str()));
        let new_ids: HashMap<&str, &str> = new_ids.collect();
        let team = self.team_columns_of_board(project_id, project, source)?;
        let team_columns = team.columns.into_iter().map(|mut column| {
            match text(column.get("id")).and_then(|id| new_ids.get(id)) {
                Some(id) => column.insert("id".to_owned(), (*id).into()),
                None => column.shift_remove("id"),
            };
            Value::Object(column)
        });
        let team_columns: Vec<Value> = team_columns.collect();
        {
            let databases = &self.inner.outside.databases;
            let connection = databases
                .project(project_id)
                .map_err(RepositoryError::from)?;
            BoardRepository::new(&connection, databases.stamps())
                .set_unwritten_team_columns(copied_board_id, &team_columns)?;
        }
        let mut local = Arc::unwrap_or_clone(local);
        let mut boards = list(local.get("boards")).cloned().unwrap_or_default();
        boards.push(json!({ "id": copied_board_id, "columns": copied }));
        local.insert("boards".to_owned(), boards.into());
        let written = self.write_local_overrides(project_id, project, local);
        self.end_write(project_id, project);
        Ok(written?)
    }
}

/// The source's entries in the local file, each with the id of the copy.
fn copied_entries(local: &Values, source: &ProjectBoard, columns: &[CopiedColumn]) -> Vec<Values> {
    let is_source = |id: &Value| columns.iter().any(|column| id == &*column.source_id);
    let source_id = Value::from(source.id.as_str());
    let entries = local_entries_of(local, Some(&source_id), source.is_home, is_source);
    let entries = entries
        .into_iter()
        .filter_map(|(_, entry)| entry.as_object());
    let copied = entries.filter_map(|entry| {
        let is_its = |column: &&CopiedColumn| {
            if is_truthy(entry.get("id")) {
                text(entry.get("id")) == Some(&column.source_id)
            } else {
                text(entry.get("name")) == Some(&column.source_name)
            }
        };
        let column = columns.iter().find(is_its)?;
        let mut entry = entry.clone();
        entry.insert("id".to_owned(), column.id.as_str().into());
        Some(entry)
    });
    copied.collect()
}
