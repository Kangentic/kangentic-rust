//! Deletes a board with every task on it (`project-board-delete.ts` of 0.77.0). Whoever asks for it has the user's yes.
//!
//! The tasks go first, each the way a card's own menu deletes one, so that its session, worktree and attachments go with
//! it. One that fails stops the rest and keeps the board with what is left on it. Then the columns and the board go in
//! one transaction, so that no half of a board is ever left.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};

use futures_util::future::{LocalBoxFuture, join};
use indexmap::IndexMap;
use kangentic_app_traits::PartError;
use kangentic_database::write_transaction;
use kangentic_db_repositories::{
    BoardRepository, SwimlaneRepository, TaskRepository, delete_swimlane_row_with_references,
};
use kangentic_shared_types::{
    Is, Project, ProjectBoard, ProjectBoardDeleteBlock as Block, ProjectBoardDeleteResult,
    ProjectBoardTaskWithAgent, Task,
};

use crate::error::ProjectBoardError;
use crate::service::{ProjectBoardService, Result, Work, as_deleted};

/// Whether a task may still go, once nothing else changes it.
pub type OnlyIf<'a> = &'a dyn Fn(&Task) -> bool;

/// A workflow that is not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfinishedWorkflow {
    pub id: String,
    pub title: String,
}

/// What the rest of the app knows of a board's tasks, and how it deletes one.
pub trait BoardTasks {
    /// Whether an agent of the task works, or is about to.
    fn has_agent(&self, task_id: &str) -> bool;

    /// The workflow that the task belongs to, unless it is done.
    ///
    /// # Errors
    /// When it cannot be read. Then nobody knows whether the task may go.
    fn unfinished_workflow(
        &self,
        task: &Task,
        project_id: &str,
    ) -> std::result::Result<Option<UnfinishedWorkflow>, PartError>;

    /// The titles of the workflows that have not started and plan a task on this board.
    ///
    /// # Errors
    /// When they cannot be read.
    fn plans_on_board(
        &self,
        project_id: &str,
        board_id: &str,
    ) -> std::result::Result<Vec<String>, PartError>;

    /// Deletes a task with all it has. False when `only_if` says no. It reports its own failure.
    ///
    /// # Errors
    /// When the task, or a part of it, is still there.
    fn delete<'a>(
        &'a self,
        project: &'a Project,
        task_id: &'a str,
        only_if: OnlyIf<'a>,
    ) -> LocalBoxFuture<'a, std::result::Result<bool, PartError>>;

    /// These tasks are gone, or may have lost a part. The main window has to read the project again, also when it asked
    /// for the delete itself.
    fn deleted(&self, project_id: &str, task_ids: Vec<String>);
}

/// What a delete of a board would take now.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardToGo {
    pub board: ProjectBoard,
    /// Those in Done too.
    pub task_ids: Vec<String>,
}

/// A board as it was when its delete began.
struct OnBoard {
    board: ProjectBoard,
    is_last: bool,
    column_ids: HashSet<String>,
    /// Those in Done too.
    tasks: Vec<Task>,
}

/// How far the delete of the tasks came.
struct TasksGone {
    /// Why it did not get through them.
    stopped: Option<Block>,
    count: usize,
}

/// What is left to do for a board that is gone.
struct BoardGone {
    column_ids: Vec<String>,
    not_saved_reason: Option<String>,
}

impl ProjectBoardService {
    /// What a delete of this board would take now, for whoever has to ask the user first. The inner error is why it may
    /// not be deleted.
    ///
    /// # Errors
    /// As [`Self::delete`].
    pub async fn what_goes(
        &self,
        project_id: &str,
        board_id: &str,
    ) -> Result<std::result::Result<BoardToGo, Block>> {
        let project = self.current_project(project_id).await?;
        let asked = board_id.to_owned();
        let on_board = self.work(&project, move |work| work.on_board(&asked));
        let on_board = on_board.await?;
        if let Some(block) = self.block(project_id, board_id, &on_board)? {
            return Ok(Err(block));
        }
        Ok(Ok(BoardToGo {
            board: on_board.board,
            task_ids: on_board.tasks.into_iter().map(|task| task.id).collect(),
        }))
    }

    /// Deletes a board with all its tasks. `agreed_task_ids` is what an agent's user said yes to: a task that is not among
    /// them stops the delete before anything goes.
    ///
    /// # Errors
    /// When the project or the board is gone, a workflow of one of its tasks cannot be read, or the database fails.
    pub async fn delete(
        &self,
        project_id: &str,
        board_id: &str,
        agreed_task_ids: Option<&HashSet<String>>,
    ) -> Result<ProjectBoardDeleteResult> {
        // Two at once would each see the other's board still there, and delete the tasks of both before one of them is
        // refused as the last.
        let _turn = self.deletes.lock().await;
        let project = self.current_project(project_id).await?;
        let asked = board_id.to_owned();
        let on_board = self.work(&project, move |work| work.on_board(&asked));
        let on_board = on_board.await?;
        if let Some(block) = self.block(project_id, board_id, &on_board)? {
            return Ok(kept(block, 0));
        }
        let is_agreed =
            |task: &Task| agreed_task_ids.is_none_or(|agreed| agreed.contains(&task.id));
        if !on_board.tasks.iter().all(is_agreed) {
            return Ok(kept(Block::TasksAdded, 0));
        }

        let gone = self.delete_tasks(&project, on_board).await;
        if let Some(block) = gone.stopped {
            return Ok(kept(block, gone.count));
        }
        let asked = board_id.to_owned();
        let removed = self.work(&project, move |work| work.remove_board(&asked));
        match removed.await? {
            Ok(board) => {
                let announcer = &self.parts.announcer;
                announcer.boards_changed(project_id, board.column_ids);
                Ok(ProjectBoardDeleteResult::Deleted {
                    deleted: Is,
                    not_saved_reason: board.not_saved_reason,
                })
            }
            Err(block) => Ok(kept(block, gone.count)),
        }
    }

    /// Why the board may not be deleted now.
    fn block(&self, project_id: &str, board_id: &str, on_board: &OnBoard) -> Result<Option<Block>> {
        if on_board.is_last {
            return Ok(Some(Block::LastBoard));
        }
        let app = &self.parts.tasks;
        let working = on_board.tasks.iter().filter(|task| app.has_agent(&task.id));
        let working: Vec<_> = working.map(named).collect();
        if !working.is_empty() {
            return Ok(Some(Block::Agents { tasks: working }));
        }

        // One that cannot be read refuses the delete. The tasks could not come back.
        let mut titles = IndexMap::new();
        for task in &on_board.tasks {
            if let Some(workflow) = app.unfinished_workflow(task, project_id)? {
                titles.insert(workflow.id, workflow.title);
            }
        }
        let mut titles: Vec<String> = titles.into_values().collect();
        titles.extend(app.plans_on_board(project_id, board_id)?);
        Ok((!titles.is_empty()).then_some(Block::Workflows { titles }))
    }

    /// Two at a time, as the delete of many cards does it. git takes the work of a project in turn anyway.
    async fn delete_tasks(&self, project: &Project, on_board: OnBoard) -> TasksGone {
        let app = &self.parts.tasks;
        let waiting = RefCell::new(VecDeque::from(on_board.tasks));
        let (stopped, attempted) = (RefCell::new(None), RefCell::new(Vec::new()));
        let count = Cell::new(0);
        let next = || {
            let may_go_on = stopped.borrow().is_none();
            may_go_on
                .then(|| waiting.borrow_mut().pop_front())
                .flatten()
        };
        let worker = || async {
            while let Some(task) = next() {
                // Asked when nothing else can change the task. One that went to another board meanwhile is not this
                // board's to delete, and an agent that started since the first look stops everything.
                let may_go = |now: &Task| {
                    if !on_board.column_ids.contains(&now.swimlane_id) {
                        return false;
                    }
                    let has_agent = app.has_agent(&task.id);
                    if has_agent {
                        let tasks = vec![named(&task)];
                        stopped.replace(Some(Block::Agents { tasks }));
                    }
                    !has_agent
                };
                match app.delete(project, &task.id, &may_go).await {
                    Ok(false) => {}
                    Ok(true) => {
                        attempted.borrow_mut().push(task.id.clone());
                        count.update(|count| count + 1);
                    }
                    Err(error) => {
                        // Its attachments may be gone though the card is still there.
                        attempted.borrow_mut().push(task.id.clone());
                        stopped.replace(Some(Block::TaskFailed {
                            display_id: task.display_id,
                            reason: error.to_string(),
                        }));
                    }
                }
            }
        };
        join(worker(), worker()).await;
        let attempted = attempted.into_inner();
        if !attempted.is_empty() {
            app.deleted(&project.id, attempted);
        }
        TasksGone {
            stopped: stopped.into_inner(),
            count: count.get(),
        }
    }
}

impl Work<'_> {
    fn on_board(&self, board_id: &str) -> Result<OnBoard> {
        let (connection, stamps) = (self.connection()?, self.databases.stamps());
        let mut boards = BoardRepository::new(&connection, stamps).list()?;
        let is_last = boards.len() <= 1;
        let Some(index) = boards.iter().position(|board| board.id == board_id) else {
            return Err(ProjectBoardError::BoardGone);
        };
        let board = boards.swap_remove(index);
        let columns = SwimlaneRepository::new(&connection, stamps).list_for_board(board_id)?;
        let repository = TaskRepository::new(&connection, stamps);
        let mut tasks = Vec::new();
        for column in &columns {
            tasks.extend(repository.list_all_in_swimlane(&column.id)?);
        }
        Ok(OnBoard {
            board,
            is_last,
            column_ids: columns.into_iter().map(|column| column.id).collect(),
            tasks,
        })
    }

    /// Takes a board without tasks out of the database and then out of the files. The inner error is why it stays.
    fn remove_board(&self, board_id: &str) -> Result<std::result::Result<BoardGone, Block>> {
        let (connection, stamps) = (self.connection()?, self.databases.stamps());
        let removed = write_transaction(&connection, |connection| {
            let boards = BoardRepository::new(connection, stamps);
            // Looked at again, because a task or the delete of another board can have come in meanwhile.
            let mut others = boards.list()?;
            others.retain(|board| board.id != board_id);
            let Some(next) = others.first() else {
                return Ok(Err(Block::LastBoard));
            };
            let columns = SwimlaneRepository::new(connection, stamps).list_for_board(board_id)?;
            let tasks = TaskRepository::new(connection, stamps);
            for column in &columns {
                if !tasks.list_all_in_swimlane(&column.id)?.is_empty() {
                    return Ok(Err(Block::TasksAdded));
                }
            }
            if boards
                .get_by_id(board_id)?
                .is_some_and(|board| board.is_home)
            {
                boards.set_home(&next.id)?;
            }
            for column in &columns {
                delete_swimlane_row_with_references(connection, &column.id)?;
            }
            boards.delete_if_empty(board_id)?;
            Ok::<_, ProjectBoardError>(Ok(columns))
        })?;
        drop(connection);
        let columns = match removed {
            Ok(columns) => columns,
            Err(block) => return Ok(Err(block)),
        };

        // The board is gone, so nothing here stops what follows. Both come before the write-back, which reads the files.
        let (project_id, folder) = (&self.project.id, self.folder());
        let column_ids: Vec<String> = columns.iter().map(|column| column.id.clone()).collect();
        self.files
            .remove_local_columns(project_id, folder, column_ids.clone());
        let names = columns.iter().map(|column| (&*column.id, &*column.name));
        let pruned = self
            .files
            .try_prune_deleted_columns(&as_deleted(names), Some(folder));
        let not_pruned_reason = pruned.err().map(|error| error.to_string());
        Ok(Ok(BoardGone {
            column_ids,
            not_saved_reason: self.write_back().or(not_pruned_reason),
        }))
    }
}

fn kept(block: Block, deleted_task_count: usize) -> ProjectBoardDeleteResult {
    ProjectBoardDeleteResult::Kept {
        deleted: Is,
        block,
        deleted_task_count,
    }
}

fn named(task: &Task) -> ProjectBoardTaskWithAgent {
    ProjectBoardTaskWithAgent {
        display_id: task.display_id,
        title: task.title.clone(),
    }
}
