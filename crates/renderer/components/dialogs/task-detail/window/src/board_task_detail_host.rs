//! The host of a task's window over the board: `BoardTaskDetailHost.tsx`. Its task is always one of the open
//! project.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    BacklogDemoteInput, Task, TaskDetailBundleConfig, TaskMoveInput, TaskUnarchiveInput,
    TaskUpdateInput,
};
use kangentic_ui_hooks::projects::use_cross_project_page::use_app_page_showing;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::window::InProject;
use kangentic_ui_stores::{Running, Shared};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, use_shown};

use crate::app::{TaskDetailApp, use_task_detail_app};
use crate::task_detail_host::{TaskDetailActions, TaskDetailHost, TaskDetailHostProvider};

struct BoardActions {
    app: TaskDetailApp,
    /// The project that was open when the window was drawn. An answer can come after another one opened.
    project_id: String,
}

impl BoardActions {
    fn project(&self) -> InProject {
        InProject::Named(Some(self.project_id.clone()).filter(|id| !id.is_empty()))
    }
}

impl TaskDetailActions for BoardActions {
    fn update_task(&self, input: TaskUpdateInput) -> Running<Result<Shared<Task>, CaughtError>> {
        self.app.board.update_task(input)
    }

    fn delete_task(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        self.app.board.delete_task(task_id)
    }

    fn move_task(
        &self,
        input: TaskMoveInput,
        skip_confirmation: bool,
    ) -> Running<Result<bool, CaughtError>> {
        let moved = self
            .app
            .board
            .move_task(input, skip_confirmation, self.project());
        self.app.start(async move { Ok(moved.await) })
    }

    fn unarchive_task(&self, input: TaskUnarchiveInput) -> Running<Result<bool, CaughtError>> {
        let restored = self.app.board.unarchive_task(input);
        self.app.start(async move { Ok(restored.await) })
    }

    fn send_to_backlog(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        let input = BacklogDemoteInput {
            task_id: task_id.to_owned(),
            priority: None,
            labels: None,
        };
        let sent = self.app.backlog.demote_task(&input, self.project());
        self.app.start(async move { sent.await.map(drop) })
    }

    fn archive_task(&self, task_id: &str) {
        self.app.board.archive_task(task_id);
    }

    fn update_attachment_count(&self, task_id: &str, delta: i32) {
        self.app
            .board
            .set(|board| board.update_attachment_count(task_id, delta));
    }

    fn refresh(&self) -> Running<()> {
        self.app.board.load_board()
    }

    fn is_move_confirm_pending(&self) -> bool {
        self.app.board.get().pending_move_confirm.is_some()
    }

    fn open_column_manager(&self, swimlane_id: &str) {
        self.app
            .board
            .set(|board| board.open_board_manager(Some(swimlane_id)));
    }

    fn use_live_task_title(&self, task_id: &str) -> Option<String> {
        use_shown(&BOARD, task_id.to_owned(), |board, task_id| {
            let task = board.tasks.iter().find(|task| task.id == *task_id);
            task.map(|task| task.title.clone())
        })
    }
}

#[component]
pub fn BoardTaskDetailHost(children: Element) -> Element {
    let app = use_task_detail_app();
    let (project_id, project_path, default_agent) =
        use_store(&app.projects, |projects| match &projects.current_project {
            Some(project) => (
                project.id.clone(),
                project.path.clone(),
                Some(project.default_agent.clone()),
            ),
            None => Default::default(),
        });
    let boards = use_store(&app.projects, ProjectsState::open_project_boards);
    let (swimlanes, shortcuts, board_manager_open) = use_shown(&BOARD, (), |board, ()| {
        (
            board.swimlanes.clone(),
            board.shortcuts.clone(),
            board.board_manager_open,
        )
    });
    let command_terminal_open =
        use_shown(&SESSIONS, (), |sessions, ()| sessions.command_bar_visible);
    let (config, settings_open) = use_store(app.configs.store(), |configs| {
        let config = &configs.config;
        let config = TaskDetailBundleConfig {
            label_colors: config.backlog.label_colors.clone(),
            default_base_branch: config.git.default_base_branch.clone(),
            worktrees_enabled: config.git.worktrees_enabled,
            agent_execution: config.agent.execution.clone(),
            browser_enabled: config.browser.as_ref().and_then(|browser| browser.enabled)
                != Some(false),
        };
        (Rc::new(config), configs.settings_open)
    });
    let page_showing = use_app_page_showing(&app.pages);
    let actions: Rc<BoardActions> = use_memo(use_reactive((&project_id,), {
        let app = app.clone();
        move |(project_id,)| {
            ByPlace(Rc::new(BoardActions {
                app: app.clone(),
                project_id,
            }))
        }
    }))()
    .0;
    let value = TaskDetailHost {
        project_id,
        project_path,
        default_agent,
        swimlanes,
        boards,
        shortcuts,
        config,
        shortcuts_suppressed: board_manager_open
            || settings_open
            || command_terminal_open
            || page_showing,
        can_open_conversation: true,
        has_column_manager: true,
        actions,
    };
    rsx! {
        TaskDetailHostProvider { value, {children} }
    }
}

/// Equal only to itself.
#[derive(Clone)]
struct ByPlace(Rc<BoardActions>);

impl PartialEq for ByPlace {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
