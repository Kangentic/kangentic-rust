//! The messages about a project's boards, for the sidebar (`handlers/project-boards.ts` of 0.77.0). Each names the project it
//! acts on, because the sidebar also shows boards of projects that are not open.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_app_traits::PartError;
use kangentic_config::outside::{ErrorReports, ReportLevel, ReportTags, caught_error};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::TaskDeletion;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_project_boards::{
    BoardAnnouncer, BoardTasks, OnlyIf, ProjectBoardService, ProjectBoardsTracker,
    UnfinishedWorkflow,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::{
    BoardsByProject, CreatedProjectBoard, OrUnknown, Project, ProjectBoardCreateInput,
    ProjectBoardDeleteResult, RenamedProjectBoard, ReorderedProjectBoards, Task, WorkflowState,
};
use kangentic_workflows::{WorkflowError, Workflows};
use serde_json::{Value, json};

use crate::app::{AppState, Background, Failure, HANDLER_STEP, MainWindow, Sessions, Timers};
use crate::register_all::messages::caught;

/// One move of a task makes several changes right after each other. The window hears of them once.
pub const PROJECT_BOARDS_PUSH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct ProjectBoardMessageParts {
    pub service: ProjectBoardService,
    pub tracker: Rc<ProjectBoardsTracker>,
    /// The ids of all projects, in the order of the sidebar.
    pub project_ids: Rc<dyn Fn() -> Result<Vec<String>, Failure>>,
    pub sessions: Rc<dyn Sessions>,
    pub window: Rc<dyn MainWindow>,
    pub app: Rc<dyn AppState>,
    /// Sends `PROJECT_BOARDS_CHANGED` to the main window.
    pub send: Rc<dyn Fn(Value)>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub reports: Arc<dyn ErrorReports>,
}

struct Shared {
    parts: ProjectBoardMessageParts,
    /// What the main window got last, as text, because the order of the projects counts too.
    last_sent: RefCell<Option<String>>,
    is_push_due: Cell<bool>,
    /// Nobody listens before somebody has asked for the list. Until then a change is only noted, so that no start reads
    /// the file of every project for nobody.
    is_asked_for: Cell<bool>,
}

/// A clone is the same one.
#[derive(Clone)]
pub struct ProjectBoardMessages(Rc<Shared>);

impl ProjectBoardMessages {
    #[must_use]
    pub fn new(parts: ProjectBoardMessageParts) -> Self {
        Self(Rc::new(Shared {
            parts,
            last_sent: RefCell::default(),
            is_push_due: Cell::default(),
            is_asked_for: Cell::default(),
        }))
    }

    /// What makes and changes the boards, for an agent's tools.
    #[must_use]
    pub fn service(&self) -> ProjectBoardService {
        self.0.parts.service.clone()
    }

    /// # Errors
    /// When the projects cannot be read.
    pub async fn list(&self, page: SenderPage) -> Result<BoardsByProject, Failure> {
        let (shared, window) = (&self.0, &self.0.parts.window);
        shared.is_asked_for.set(true);
        let boards = shared.current().await?;
        // Only the main window is told of a change, so what another one reads does not count.
        if !window.is_destroyed() && !page.is_destroyed && page.id == window.page_id() {
            let sent = json!(boards).to_string();
            shared.last_sent.replace(Some(sent));
        }
        Ok(boards)
    }

    /// # Errors
    /// As the service.
    pub async fn create(
        &self,
        project_id: &str,
        input: ProjectBoardCreateInput,
    ) -> Result<CreatedProjectBoard, Failure> {
        let service = &self.0.parts.service;
        let source = input.source_board_id.filter(|id| !id.is_empty());
        Ok(match source {
            Some(source) => service.duplicate(project_id, source, input.name).await?,
            None => service.create(project_id, input.name).await?,
        })
    }

    /// # Errors
    /// As the service.
    pub async fn rename(
        &self,
        project_id: &str,
        board_id: String,
        name: String,
    ) -> Result<RenamedProjectBoard, Failure> {
        let service = &self.0.parts.service;
        Ok(service.rename(project_id, board_id, name).await?)
    }

    /// # Errors
    /// As the service.
    pub async fn reorder(
        &self,
        project_id: &str,
        board_ids: Vec<String>,
    ) -> Result<ReorderedProjectBoards, Failure> {
        Ok(self.0.parts.service.reorder(project_id, board_ids).await?)
    }

    /// Deletes the board with all its tasks. The sidebar has asked the user.
    ///
    /// # Errors
    /// As the service.
    pub async fn delete(
        &self,
        project_id: &str,
        board_id: &str,
    ) -> Result<ProjectBoardDeleteResult, Failure> {
        let service = &self.0.parts.service;
        Ok(service.delete(project_id, board_id, None).await?)
    }

    /// The app calls this when a session changed or is gone.
    pub fn sessions_changed(&self) {
        let shared = &self.0;
        if !shared.is_asked_for.get() || shared.is_push_due.replace(true) {
            return;
        }
        let pushing = Rc::clone(shared);
        shared
            .parts
            .timers
            .after(PROJECT_BOARDS_PUSH_DEBOUNCE, move || {
                pushing.is_push_due.set(false);
                let background = Rc::clone(&pushing.parts.background);
                background.spawn(Box::pin(async move { pushing.push().await }));
            });
    }

    /// The app calls this for each change of a board, its tasks or its columns, and for a file of a board that was applied.
    pub fn boards_changed(&self, project_id: &str) {
        self.0.parts.tracker.mark_changed(project_id);
        self.sessions_changed();
    }
}

impl Shared {
    async fn current(&self) -> Result<BoardsByProject, Failure> {
        let project_ids = (self.parts.project_ids)()?;
        let sessions = self.parts.sessions.list();
        let boards = self
            .parts
            .tracker
            .current(&project_ids, &sessions, |error| {
                self.warn(error, "boards_read");
                tracing::error!("[project-boards] Failed to read a project's boards: {error}");
            });
        Ok(boards.await)
    }

    async fn push(&self) {
        let nobody_sees_it =
            || self.parts.app.is_shutting_down() || self.parts.window.is_destroyed();
        if nobody_sees_it() {
            return;
        }
        let boards = match self.current().await {
            Ok(boards) => json!(boards),
            // The sidebar keeps the boards it last had, and the next change tries again.
            Err(error) => {
                self.warn(&*error, "boards_push");
                tracing::error!("[project-boards] Failed to push the boards: {error}");
                return;
            }
        };
        let text = boards.to_string();
        if nobody_sees_it() || self.last_sent.borrow().as_ref() == Some(&text) {
            return;
        }
        self.last_sent.replace(Some(text));
        (self.parts.send)(boards);
    }

    /// Nothing the user did has failed, so it is no more than a warning.
    fn warn(&self, error: &(dyn std::error::Error + 'static), step: &str) {
        let tags =
            ReportTags::from_iter([("area", "projects".to_owned()), ("step", step.to_owned())]);
        let level = ReportLevel::Warning;
        self.parts
            .reports
            .report(HANDLER_STEP, &caught_error(error), tags, level);
    }
}

/// Tells everybody who follows a board, and has the main window read the project again.
#[derive(Debug, Clone)]
pub struct AnnouncedBoards(pub TaskWriteAnnouncer);

impl BoardAnnouncer for AnnouncedBoards {
    fn boards_changed(&self, project_id: &str, column_ids: Vec<String>) {
        let change = TaskBoardChange {
            change: BoardChange::SwimlaneUpdated,
            ids: column_ids,
        };
        self.0.board_change(Some(project_id), &change);
        self.0.reload_in_main_window(project_id);
    }
}

/// The tasks of a board that is to go, as the app has them.
#[derive(Clone)]
pub struct AppBoardTasks {
    /// `hasLiveOrStartingSession`
    pub has_agent: Rc<dyn Fn(&str) -> bool>,
    pub workflows: Rc<Workflows>,
    pub deletion: Rc<TaskDeletion>,
    pub announcer: TaskWriteAnnouncer,
}

impl BoardTasks for AppBoardTasks {
    fn has_agent(&self, task_id: &str) -> bool {
        (self.has_agent)(task_id)
    }

    fn unfinished_workflow(
        &self,
        task: &Task,
        project_id: &str,
    ) -> Result<Option<UnfinishedWorkflow>, PartError> {
        let workflow = self.workflows.workflow_of_task(task, project_id);
        let open = workflow
            .map_err(of_workflow)?
            .filter(|workflow| workflow.state != OrUnknown::Known(WorkflowState::Done));
        Ok(open.map(|workflow| UnfinishedWorkflow {
            id: workflow.id,
            title: workflow.title,
        }))
    }

    fn plans_on_board(&self, project_id: &str, board_id: &str) -> Result<Vec<String>, PartError> {
        let planned = self.workflows.drafts_planned_on_board(project_id, board_id);
        planned.map_err(of_workflow)
    }

    fn delete<'a>(
        &'a self,
        project: &'a Project,
        task_id: &'a str,
        only_if: OnlyIf<'a>,
    ) -> LocalBoxFuture<'a, Result<bool, PartError>> {
        Box::pin(async move {
            let (id, path) = (Some(&*project.id), Some(&*project.path));
            let deleting = self
                .deletion
                .delete_task_with_cleanup(id, path, task_id, Some(only_if));
            deleting.await.map_err(|error| {
                let tags = [("area", "project_boards"), ("step", "delete_task")];
                self.announcer
                    .reports
                    .report(HANDLER_STEP, &*error, &tags, &[]);
                PartError::Failed(caught(&*error))
            })
        })
    }

    fn deleted(&self, project_id: &str, task_ids: Vec<String>) {
        let change = TaskBoardChange {
            change: BoardChange::TaskDeleted,
            ids: task_ids,
        };
        self.announcer.board_change(Some(project_id), &change);
        self.announcer.reload_in_main_window(project_id);
    }
}

fn of_workflow(error: WorkflowError) -> PartError {
    PartError::Failed(caught(&error))
}

impl fmt::Debug for AppBoardTasks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppBoardTasks")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectBoardMessageParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectBoardMessageParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectBoardMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectBoardMessages")
            .finish_non_exhaustive()
    }
}
