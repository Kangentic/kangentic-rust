//! Every project's boards, for the project sidebar: each board's number of tasks, and which board a task with a session is
//! on, so that a board can show its own agents (`project-boards-tracker.ts` of 0.77.0).
//!
//! The sidebar lists projects that nobody has opened. Their databases are only looked at, because an open one is brought
//! up to date and kept. A database from before boards has no table for them and is left out. The sidebar draws it as one
//! board.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_config::databases::Databases;
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_types::{BoardsByProject, ProjectBoardSummary, ProjectBoards, Session};
use rusqlite::{Connection, OptionalExtension as _};

/// The id and the name of each board, and whether it is the home board, in the order the user gave them. Empty for a
/// database from before boards.
pub(crate) fn read_board_rows(
    connection: &Connection,
) -> rusqlite::Result<Vec<(String, Option<String>, bool)>> {
    let sql = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'boards'";
    if !connection.prepare(sql)?.exists([])? {
        return Ok(Vec::new());
    }
    let sql = "SELECT id, name, is_home FROM boards ORDER BY position ASC, rowid ASC";
    connection
        .prepare(sql)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

/// One project's boards, and the board of each of these tasks. None when it has no boards to show.
///
/// # Errors
/// When `SQLite` fails.
pub fn read_boards(
    connection: &Connection,
    task_ids: &BTreeSet<String>,
) -> rusqlite::Result<Option<ProjectBoards>> {
    let rows = read_board_rows(connection)?;
    let Some((home_id, ..)) = rows.iter().find(|(.., is_home)| *is_home) else {
        return Ok(None);
    };
    // A column that an older version added has no board, which reads as the home board.
    let sql = "
        SELECT COALESCE(lane.board_id, ?) AS board_id, COUNT(*) AS task_count
        FROM tasks task JOIN swimlanes lane ON lane.id = task.swimlane_id
        GROUP BY 1";
    let counts = connection
        .prepare(sql)?
        .query_map([home_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<String, i64>>>()?;
    let mut board_id_by_task_id = IndexMap::new();
    if rows.len() > 1 {
        let sql = "
            SELECT COALESCE(lane.board_id, ?) AS board_id
            FROM tasks task JOIN swimlanes lane ON lane.id = task.swimlane_id
            WHERE task.id = ?";
        let mut board_of_task = connection.prepare(sql)?;
        for task_id in task_ids {
            let board_id = board_of_task
                .query_row([home_id, task_id], |row| row.get(0))
                .optional()?;
            if let Some(board_id) = board_id {
                board_id_by_task_id.insert(task_id.clone(), board_id);
            }
        }
    }
    let boards = rows.iter().map(|(id, name, _)| ProjectBoardSummary {
        id: id.clone(),
        name: name.clone(),
        is_home: id == home_id,
        task_count: counts.get(id).copied().unwrap_or(0).into(),
    });
    Ok(Some(ProjectBoards {
        boards: boards.collect(),
        board_id_by_task_id,
    }))
}

struct Cached {
    boards: Option<ProjectBoards>,
    /// Read from a closed database that had no table for boards. Opening the project adds it.
    is_from_before_boards: bool,
    /// The tasks with sessions that it was read for.
    task_ids: BTreeSet<String>,
}

/// Keeps the last answer of each project. It is read again after a write to its boards, or when its tasks with sessions
/// are others. An agent that begins or ends its turn changes neither, and costs one look at the list of sessions.
pub struct ProjectBoardsTracker {
    databases: Arc<Databases>,
    cache: RefCell<HashMap<String, Cached>>,
    changed: RefCell<HashSet<String>>,
}

impl ProjectBoardsTracker {
    #[must_use]
    pub fn new(databases: Arc<Databases>) -> Self {
        Self {
            databases,
            cache: RefCell::default(),
            changed: RefCell::default(),
        }
    }

    /// The boards of this project were written, so the next [`current`](Self::current) reads it again.
    pub fn mark_changed(&self, project_id: &str) {
        self.changed.borrow_mut().insert(project_id.to_owned());
    }

    /// The boards of these projects, in their order. It reads on the thread that asks, and lets other work of that thread
    /// go between two projects.
    ///
    /// A project that cannot be read keeps the boards it had, and `on_read_failure` is told. It is read again only after
    /// its next change, or a locked file would be opened at every change of a session.
    pub async fn current(
        &self,
        project_ids: &[String],
        sessions: &[Session],
        on_read_failure: impl Fn(&RepositoryError),
    ) -> BoardsByProject {
        let mut tasks_of: HashMap<&str, BTreeSet<String>> = HashMap::new();
        // A Command Terminal and a workflow's own agent are on no board.
        let on_boards = sessions
            .iter()
            .filter(|session| session.transient != Some(true) && !session.task_id.is_empty());
        for session in on_boards {
            let tasks = tasks_of.entry(&session.project_id).or_default();
            tasks.insert(session.task_id.clone());
        }
        let mut has_read = false;
        for project_id in project_ids {
            let task_ids = tasks_of.remove(project_id.as_str()).unwrap_or_default();
            if !self.has_to_read(project_id, &task_ids) {
                continue;
            }
            if has_read {
                tokio::task::yield_now().await;
            }
            has_read = true;
            // Right before the read, so that a change during the wait counts for it and a later one for the next.
            self.changed.borrow_mut().remove(project_id);
            self.read_again(project_id, task_ids, &on_read_failure);
        }
        let mut cache = self.cache.borrow_mut();
        let known: HashSet<&String> = project_ids.iter().collect();
        let boards = project_ids.iter().filter_map(|project_id| {
            let boards = cache.get(project_id)?.boards.clone()?;
            Some((project_id.clone(), boards))
        });
        let boards = boards.collect();
        cache.retain(|project_id, _| known.contains(project_id));
        boards
    }

    fn has_to_read(&self, project_id: &str, task_ids: &BTreeSet<String>) -> bool {
        let cache = self.cache.borrow();
        let Some(cached) = cache.get(project_id) else {
            return true;
        };
        // With one board nobody asks which one a task is on.
        let has_several = || {
            let boards = cached.boards.as_ref();
            boards.is_some_and(|boards| boards.boards.len() > 1)
        };
        self.changed.borrow().contains(project_id)
            || (cached.task_ids != *task_ids && has_several())
            || (cached.is_from_before_boards && self.is_open(project_id))
    }

    fn is_open(&self, project_id: &str) -> bool {
        self.databases.open_project(project_id).is_some()
    }

    fn read_again(
        &self,
        project_id: &str,
        task_ids: BTreeSet<String>,
        on_read_failure: &impl Fn(&RepositoryError),
    ) {
        let read = self.read(project_id, &task_ids);
        let mut cache = self.cache.borrow_mut();
        let (boards, is_from_before_boards) = match read {
            Ok(boards) => {
                let is_from_before_boards = boards.is_none() && !self.is_open(project_id);
                (boards, is_from_before_boards)
            }
            Err(error) => {
                on_read_failure(&error);
                let kept = cache.remove(project_id).and_then(|cached| cached.boards);
                (kept, false)
            }
        };
        let cached = Cached {
            boards,
            is_from_before_boards,
            task_ids,
        };
        cache.insert(project_id.to_owned(), cached);
    }

    fn read(
        &self,
        project_id: &str,
        task_ids: &BTreeSet<String>,
    ) -> Result<Option<ProjectBoards>, RepositoryError> {
        if let Some(connection) = self.databases.open_project(project_id) {
            return Ok(read_boards(&connection, task_ids)?);
        }
        let peeked = self
            .databases
            .peek_project(project_id, |connection| read_boards(connection, task_ids))?;
        Ok(peeked.flatten())
    }
}

impl std::fmt::Debug for ProjectBoardsTracker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProjectBoardsTracker")
            .finish_non_exhaustive()
    }
}
