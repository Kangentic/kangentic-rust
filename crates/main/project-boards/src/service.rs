//! Makes, copies, renames and orders the boards of a project (`project-board-service.ts` of 0.77.0). `delete.rs` deletes one.
//!
//! Every change first takes in what a git pull brought to the files of a project that is not open. Then it checks,
//! writes the database and writes the files in one piece of work, so two changes at once cannot both find a name free.
//! A file that could not be written is no failure: the board is there, and the answer says why the team has not got it.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_app_traits::Projects;
use kangentic_config::config::{BoardConfigManager, CopiedColumn, Values, quoted, string_of};
use kangentic_config::databases::{DatabaseConnection, Databases};
use kangentic_database::{DEFAULT_SWIMLANES, write_transaction};
use kangentic_db_repositories::{BoardRepository, RepositoryError, SwimlaneRepository};
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::js::{is_truthy, trim};
use kangentic_shared_domain::project_boards::{FIRST_BOARD_NAME, board_name_of, board_with_name};
use kangentic_shared_types::{
    CreatedProjectBoard, Project, ProjectBoard, RenamedProjectBoard, ReorderedProjectBoards,
};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::delete::BoardTasks;
use crate::error::ProjectBoardError;

pub(crate) type Result<T> = std::result::Result<T, ProjectBoardError>;

/// Who tells the rest of the app that boards changed.
pub trait BoardAnnouncer {
    /// The boards of a project, or these columns of them, changed. The main window has to read the project again, also
    /// when it asked for the change itself.
    fn boards_changed(&self, project_id: &str, column_ids: Vec<String>);
}

#[derive(Clone)]
pub struct ProjectBoardParts {
    pub projects: Arc<dyn Projects>,
    pub databases: Arc<Databases>,
    pub files: BoardConfigManager,
    pub announcer: Rc<dyn BoardAnnouncer>,
    pub tasks: Rc<dyn BoardTasks>,
}

/// Where a copy of a board goes, and its name there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyTarget {
    pub project_id: String,
    pub name: String,
}

/// A clone is the same one.
#[derive(Clone)]
pub struct ProjectBoardService {
    pub(crate) parts: ProjectBoardParts,
    /// Held while a board is deleted.
    pub(crate) deletes: Rc<Mutex<()>>,
}

impl ProjectBoardService {
    #[must_use]
    pub fn new(parts: ProjectBoardParts) -> Self {
        Self {
            parts,
            deletes: Rc::default(),
        }
    }

    /// A new board with a To Do and a Done column.
    ///
    /// # Errors
    /// When the project is gone, the name is empty or taken, or the database fails.
    pub async fn create(&self, project_id: &str, name: String) -> Result<CreatedProjectBoard> {
        let project = self.current_project(project_id).await?;
        self.change(project, move |work| {
            let name = work.free_name(&name, None)?;
            let id = work.new_id();
            let columns = work.with_system_columns(Vec::new());
            work.insert_board(id, name, &columns, || Ok(()))
        })
        .await
    }

    /// A new board with the columns, settings and automations of another one, and none of its tasks. Settings that only
    /// this computer has stay its own: the copies get their own entries in `kangentic.local.json`.
    ///
    /// # Errors
    /// When the project or the board is gone, the name is empty or taken, a file cannot be read, a file that has to be
    /// written first cannot be, or the database fails. Then there is no new board.
    pub async fn duplicate(
        &self,
        project_id: &str,
        source_board_id: String,
        name: String,
    ) -> Result<CreatedProjectBoard> {
        let project = self.current_project(project_id).await?;
        self.change(project, move |work| work.duplicate(&source_board_id, &name))
            .await
    }

    /// Copies a board into another project, for an agent. Only what the team of the source shares goes along. The notes of
    /// the answer say what was left out and what may not work there.
    ///
    /// # Errors
    /// As [`Self::duplicate`], for both projects.
    pub async fn copy_to_project(
        &self,
        project_id: &str,
        board_id: String,
        target: CopyTarget,
    ) -> Result<CreatedProjectBoard> {
        let source = self.current_project(project_id).await?;
        let project = self.current_project(&target.project_id).await?;
        self.change(project, move |work| {
            let source = work.of(&source);
            source.copy_into(work, &board_id, &target.name)
        })
        .await
    }

    /// # Errors
    /// When the project or the board is gone, the name is empty or another board has it, or the database fails.
    pub async fn rename(
        &self,
        project_id: &str,
        board_id: String,
        name: String,
    ) -> Result<RenamedProjectBoard> {
        let project = self.current_project(project_id).await?;
        self.change(project, move |work| {
            work.board(&board_id)?;
            let name = work.free_name(&name, Some(&board_id))?;
            let board = work.boards(|boards| boards.rename(&board_id, &name))?;
            let not_saved_reason = work.write_back();
            let answer = RenamedProjectBoard {
                board,
                not_saved_reason,
            };
            Ok((answer, Vec::new()))
        })
        .await
    }

    /// `board_ids` is the whole new order.
    ///
    /// # Errors
    /// When the project is gone, the order leaves a board out or names one twice, or the database fails.
    pub async fn reorder(
        &self,
        project_id: &str,
        board_ids: Vec<String>,
    ) -> Result<ReorderedProjectBoards> {
        let project = self.current_project(project_id).await?;
        self.change(project, move |work| {
            work.boards(|boards| boards.reorder(&board_ids))?;
            let not_saved_reason = work.write_back();
            Ok((ReorderedProjectBoards { not_saved_reason }, Vec::new()))
        })
        .await
    }

    /// The boards of a project in their order. A git pull can have added one, so its files are taken in first.
    ///
    /// # Errors
    /// When the project is gone, a file cannot be read or the database fails.
    pub async fn boards(&self, project_id: &str) -> Result<Vec<ProjectBoard>> {
        let project = self.current_project(project_id).await?;
        self.work(&project, |work| work.boards(|boards| boards.list()))
            .await
    }

    /// The boards as the last change left them. After a change that could not be written to `kangentic.json`,
    /// [`Self::boards`] would take the old file in and undo it.
    ///
    /// # Errors
    /// When the project is gone or the database fails.
    pub async fn boards_after_change(&self, project_id: &str) -> Result<Vec<ProjectBoard>> {
        let project = self.project(project_id)?;
        self.work(&project, |work| work.boards(|boards| boards.list()))
            .await
    }

    /// The names of a board's columns in their order, as the last change left them.
    ///
    /// # Errors
    /// As [`Self::boards_after_change`].
    pub async fn column_names(&self, project_id: &str, board_id: String) -> Result<Vec<String>> {
        let project = self.project(project_id)?;
        self.work(&project, move |work| {
            let connection = work.connection()?;
            let columns = SwimlaneRepository::new(&connection, work.databases.stamps());
            let columns = columns.list_for_board(&board_id)?;
            Ok(columns.into_iter().map(|column| column.name).collect())
        })
        .await
    }

    /// The project, with its files taken in first when it is not open.
    pub(crate) async fn current_project(&self, project_id: &str) -> Result<Project> {
        let project = self.project(project_id)?;
        let (files, folder) = (&self.parts.files, Path::new(&project.path));
        files.catch_up_with_files(&project.id, folder).await?;
        Ok(project)
    }

    fn project(&self, project_id: &str) -> Result<Project> {
        let project = self.parts.projects.get(project_id)?;
        project.ok_or_else(|| ProjectBoardError::ProjectGone(project_id.to_owned()))
    }

    /// Does the whole of a change, and then tells the app of it. `work` also gives the columns that are new.
    async fn change<T: Send + 'static>(
        &self,
        project: Project,
        work: impl FnOnce(&Work<'_>) -> Result<(T, Vec<String>)> + Send + 'static,
    ) -> Result<T> {
        let (answer, column_ids) = self.work(&project, work).await?;
        self.parts.announcer.boards_changed(&project.id, column_ids);
        Ok(answer)
    }

    /// Does one piece of work on a thread that may wait for the disk.
    pub(crate) async fn work<T: Send + 'static>(
        &self,
        project: &Project,
        work: impl FnOnce(&Work<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (databases, project) = (Arc::clone(&self.parts.databases), project.clone());
        let done = self.parts.files.later(move |files| {
            work(&Work {
                files,
                databases: &databases,
                project: &project,
            })
        });
        done.await.ok_or(ProjectBoardError::NotDone)?
    }
}

/// One change of one project, on the thread that does it.
pub(crate) struct Work<'a> {
    pub(crate) files: &'a BoardConfigManager,
    pub(crate) databases: &'a Databases,
    pub(crate) project: &'a Project,
}

impl Work<'_> {
    /// The same for another project.
    fn of<'a>(&'a self, project: &'a Project) -> Work<'a> {
        Work { project, ..*self }
    }

    pub(crate) fn folder(&self) -> &Path {
        Path::new(&self.project.path)
    }

    /// Not held while a file is written, but for what has to be undone together with it.
    pub(crate) fn connection(&self) -> Result<DatabaseConnection> {
        let opened = self.databases.project(&self.project.id);
        Ok(opened.map_err(RepositoryError::from)?)
    }

    fn new_id(&self) -> String {
        self.databases.stamps().new_id()
    }

    fn boards<T>(
        &self,
        work: impl FnOnce(&BoardRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Result<T> {
        let connection = self.connection()?;
        Ok(work(&BoardRepository::new(
            &connection,
            self.databases.stamps(),
        ))?)
    }

    fn board(&self, id: &str) -> Result<ProjectBoard> {
        self.boards(|boards| boards.get_by_id(id))?
            .ok_or(ProjectBoardError::BoardGone)
    }

    /// The name without the spaces around it, once no other board has it. `except` is the board that gets it.
    fn free_name(&self, name: &str, except: Option<&str>) -> Result<String> {
        let name = trim(name);
        if name.is_empty() {
            return Err(ProjectBoardError::NoName);
        }
        let boards = self.boards(|boards| boards.list())?;
        match board_with_name(&boards, name, except) {
            Some(taken) => Err(ProjectBoardError::NameTaken(
                board_name_of(taken).to_owned(),
            )),
            None => Ok(name.to_owned()),
        }
    }

    /// Every board has a To Do first and a Done last, whatever it was copied from.
    fn with_system_columns(&self, columns: Vec<Values>) -> Vec<Values> {
        let missing = |role: &str| {
            let role_of =
                |column: &Values| column.get("role").and_then(Value::as_str) == Some(role);
            let has_it = columns.iter().any(role_of);
            let default = DEFAULT_SWIMLANES
                .iter()
                .find(|column| !has_it && column.role == Some(role))?;
            Some(Values::from_iter([
                ("id".to_owned(), self.new_id().into()),
                ("name".to_owned(), default.name.into()),
                ("role".to_owned(), role.into()),
                ("color".to_owned(), default.color.into()),
                ("icon".to_owned(), default.icon.into()),
            ]))
        };
        let (todo, done) = (missing("todo"), missing("done"));
        todo.into_iter().chain(columns).chain(done).collect()
    }

    /// Adds a board and its columns in one transaction, and names the home board when this is the second one. `also_write`
    /// runs last in there, so that a failure of it leaves no board behind.
    fn insert_board(
        &self,
        id: String,
        name: String,
        columns: &[Values],
        also_write: impl FnOnce() -> Result<()>,
    ) -> Result<(CreatedProjectBoard, Vec<String>)> {
        let (project_id, stamps) = (&self.project.id, self.databases.stamps());
        let connection = self.connection()?;
        let mut created = write_transaction(&connection, |connection| {
            let boards = BoardRepository::new(connection, stamps);
            let home = boards.home()?;
            let named_first_board = home.name.is_none();
            if named_first_board {
                boards.rename(&home.id, FIRST_BOARD_NAME)?;
            }
            let board = boards.create(name, Some(id))?;
            let notes = self
                .files
                .import_board_columns(project_id, &board.id, columns)?;
            also_write()?;
            Ok::<_, ProjectBoardError>(CreatedProjectBoard {
                board,
                named_first_board,
                notes,
                not_saved_reason: None,
            })
        })?;
        drop(connection);
        created.not_saved_reason = self.write_back();
        let connection = self.connection()?;
        let columns =
            SwimlaneRepository::new(&connection, stamps).list_for_board(&created.board.id)?;
        let column_ids = columns.into_iter().map(|column| column.id).collect();
        Ok((created, column_ids))
    }

    /// Why the files were not written. None when they were.
    pub(crate) fn write_back(&self) -> Option<String> {
        self.files
            .write_back_for_project(&self.project.id, self.folder())
    }

    fn duplicate(&self, source_id: &str, name: &str) -> Result<(CreatedProjectBoard, Vec<String>)> {
        let (project_id, folder) = (&self.project.id, self.folder());
        let source = self.board(source_id)?;
        let name = self.free_name(name, None)?;
        self.files
            .assert_local_columns_copyable(project_id, folder)?;
        // Read as one without Board Profiles, it would leave the copy without its settings and not say so.
        self.files.assert_team_file_readable(folder)?;

        let (copies, columns) = self.files.copy_of_columns(project_id, &source.id)?;
        // Written first, because a file that cannot be written then refuses the copy before anything exists.
        let has_profiles = self.copy_profile_entries(&copies)?;
        let id = self.new_id();
        let columns = self.with_system_columns(columns);
        let inserted = self.insert_board(id.clone(), name, &columns, || {
            Ok(self
                .files
                .copy_local_columns(project_id, folder, &source, &id, &copies)?)
        });
        if inserted.is_err() && has_profiles {
            // It reports its own failure. An entry that stays names a column that does not exist, which nothing reads.
            let names = copies.iter().map(|copy| (&*copy.id, &*copy.source_name));
            self.files
                .prune_deleted_columns(&as_deleted(names), Some(folder));
        }
        inserted
    }

    /// Gives each copied column the settings that every Board Profile has for its source. Whether any had some.
    fn copy_profile_entries(&self, copies: &[CopiedColumn]) -> Result<bool> {
        let folder = Some(self.folder());
        let mut profiles = self.files.board_profiles(folder);
        let mut has_copied = false;
        for profile in &mut profiles {
            let Some(columns) = profile.get_mut("columns").and_then(Value::as_object_mut) else {
                continue;
            };
            for copy in copies {
                let entry = columns
                    .get(&copy.source_id)
                    .filter(|entry| is_truthy(entry));
                if let Some(entry) = entry.cloned() {
                    columns.insert(copy.id.clone(), entry);
                    has_copied = true;
                }
            }
        }
        if has_copied {
            self.files.set_board_profiles(profiles, folder)?;
        }
        Ok(has_copied)
    }

    /// Copies a board of this project into the one of `target`.
    fn copy_into(
        &self,
        target: &Work<'_>,
        board_id: &str,
        name: &str,
    ) -> Result<(CreatedProjectBoard, Vec<String>)> {
        let board = self.board(board_id)?;
        let name = target.free_name(name, None)?;
        let folder = self.folder();
        let team = self
            .files
            .team_columns_of_board(&self.project.id, folder, &board)?;

        let id = target.new_id();
        let mut columns = team.columns.clone();
        for column in &mut columns {
            column.insert("id".to_owned(), target.new_id().into());
        }
        let columns = target.with_system_columns(columns);
        let (mut created, column_ids) = target.insert_board(id, name, &columns, || Ok(()))?;

        let notes = &mut created.notes;
        if !team.personal_columns.is_empty() {
            notes.push(format!(
                "Left out, because only this computer's kangentic.local.json has them: {}.",
                quoted(team.personal_columns.iter())
            ));
        }
        if !team.overridden_columns.is_empty() {
            notes.push(format!(
                "Copied with the team's settings, not this computer's own: {}.",
                quoted(team.overridden_columns.iter())
            ));
        }
        let source_ids: HashSet<&str> = team
            .columns
            .iter()
            .filter_map(|column| column.get("id")?.as_str())
            .collect();
        let profiles = self.files.board_profiles(Some(folder));
        let names: Vec<String> = profiles
            .iter()
            .filter(|profile| {
                let columns = profile.get("columns").and_then(Value::as_object);
                columns.is_some_and(|columns| {
                    columns.keys().any(|id| source_ids.contains(id.as_str()))
                })
            })
            // Kept from 0.77.0: a profile without a name is called "undefined", and one whose name is an object
            // "[object Object]".
            .map(|profile| {
                let name = profile.get("name");
                name.map_or_else(|| "undefined".to_owned(), string_of)
            })
            .collect();
        if !names.is_empty() {
            notes.push(format!(
                "Settings from these Board Profiles were not copied: {}.",
                quoted(names.iter())
            ));
        }
        if team
            .columns
            .iter()
            .any(|column| column.contains_key("automations"))
        {
            notes.push(format!(
                "Its automations were copied as they are. Check that any script, label or address they name exists in {}.",
                target.project.name
            ));
        }
        Ok((created, column_ids))
    }
}

/// All columns of a board that is gone, by their ids and names.
pub(crate) fn as_deleted<'a>(
    columns: impl Iterator<Item = (&'a str, &'a str)> + Clone,
) -> Vec<DeletedColumn> {
    let board_column_ids: HashSet<String> = columns.clone().map(|(id, _)| id.to_owned()).collect();
    let deleted = columns.map(|(id, name)| DeletedColumn {
        id: id.to_owned(),
        name: name.to_owned(),
        board_column_ids: board_column_ids.clone(),
    });
    deleted.collect()
}

impl fmt::Debug for ProjectBoardService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectBoardService")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectBoardParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectBoardParts")
            .finish_non_exhaustive()
    }
}
