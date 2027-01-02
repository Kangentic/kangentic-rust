//! The menu of a right click on a card of the canvas: the board's own, for a task that can be on another board.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BoardName, Number, Swimlane, SwimlaneRole, Task, TaskMoveInput, WorkflowSummary,
    WorkflowViewTask,
};
use kangentic_ui_board::board_page::{BoardPage, IPC_ERROR_TEXTS, lane_role};
use kangentic_ui_board::card::task_card_view::use_task_card_view_model;
use kangentic_ui_board::task_menus::task_context_menu::{MenuSessionToggle, TaskContextMenu};
use kangentic_ui_common::asking::use_life;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;
use kangentic_ui_hooks::ipc_error::{as_sentence, describe_ipc_error, ipc_error_was_reported};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::EXTERNAL_LINK;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::{Callback as ToastCallback, NewToast};
use kangentic_ui_stores_board::board::moved_to_board_message;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::{InProject, ToastVariant};
use kangentic_ui_stores_board::{Rows, Shared};
use kangentic_ui_utils_board::board::board_workflow::{
    BoardWorkflow, MoveTarget, board_move_refusal, board_workflow_of, send_away_refusal,
};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::tasks::open_task_from_notification::TaskWindows;
use kangentic_ui_utils_text::tasks::session_toggle::{
    SessionToggleDirection, run_session_toggle, session_toggle_row_for,
};
use kangentic_ui_utils_text::tasks::task_automations::{
    TaskAutomationsContext, offers_automations_switch, toggle_task_automations,
};
use kangentic_ui_utils_text::tasks::workflow_refusal::task_stopped_now;
use kangentic_window_api::messages::{monitor, tasks};

use crate::app::use_workflows_app;
use crate::detail::use_workflows_detail_ownership::request_workflows_detail;

/// A task that the user asked to delete, and its project.
#[derive(Clone, PartialEq)]
pub struct TaskToDelete {
    pub task: Shared<Task>,
    pub project_id: String,
}

/// A task as its own project has it, read once for a card of another board.
#[derive(Clone, PartialEq)]
struct Elsewhere {
    task: Shared<Task>,
    swimlanes: Rows<Swimlane>,
    boards: Vec<BoardName>,
}

/// What the menu acts on.
#[derive(Clone)]
struct MenuTask {
    page: BoardPage,
    task: Shared<Task>,
    project_id: String,
    swimlanes: Rows<Swimlane>,
    boards: Vec<BoardName>,
}

impl MenuTask {
    fn lane(&self, lane_id: &str) -> Option<&Shared<Swimlane>> {
        self.swimlanes.iter().find(|lane| lane.id == lane_id)
    }

    fn open_from_toast(&self) -> ToastCallback {
        let (page, project_id, task_id) = (
            self.page.clone(),
            self.project_id.clone(),
            self.task.id.clone(),
        );
        ToastCallback::new(move || page.open_task(&project_id, &task_id))
    }

    fn report_moved(&self, target_name: &str, other_board_message: Option<String>) {
        let message = other_board_message.unwrap_or_else(|| {
            t!(
                "\"{taskTitle}\" is now in {targetName}.",
                taskTitle = self.task.title.as_str(),
                targetName = target_name
            )
        });
        let mut toast = NewToast::timed(ToastVariant::Success, t!("Task moved"), message);
        toast.on_open = Some(self.open_from_toast());
        self.page.toasts.add_toast(toast);
    }

    fn move_to(&self, target_swimlane_id: String, on_this_board: bool) {
        let target_name = self.lane(&target_swimlane_id).map_or_else(
            || t!("column", context: "stand-in for a column name"),
            |lane| lane.name.clone(),
        );
        let other_board_message = moved_to_board_message(
            &self.task.title,
            &self.task.swimlane_id,
            &target_swimlane_id,
            &self.swimlanes,
            &self.boards,
        );
        let input = TaskMoveInput {
            task_id: self.task.id.clone(),
            target_swimlane_id,
            target_position: None,
        };
        let this = self.clone();
        drop(self.page.start(async move {
            if on_this_board {
                let project = InProject::from(this.page.project_id());
                let moved = this.page.board.move_task(input, false, project).await;
                if moved && this.page.board.get().pending_move_confirm.is_none() {
                    this.report_moved(&target_name, other_board_message);
                }
                return;
            }
            let moved = this.page.ask(tasks::Move {
                input,
                project_id: Some(this.project_id.clone()),
            });
            match moved.await {
                Ok(()) => this.report_moved(&target_name, other_board_message),
                Err(error) => {
                    let message = t!(
                        "\"{taskTitle}\": {reason}",
                        taskTitle = this.task.title.as_str(),
                        reason = as_sentence(&describe_ipc_error(&error, None))
                    );
                    this.page.toasts.add_toast(NewToast {
                        reported: ipc_error_was_reported(&error),
                        on_open: Some(this.open_from_toast()),
                        ..NewToast::timed(ToastVariant::Warning, t!("Couldn't move task"), message)
                    });
                }
            }
            this.page
                .others
                .resync_board_after_monitor_write(&this.project_id);
        }));
    }

    fn toggle_session(&self, direction: SessionToggleDirection) {
        let this = self.clone();
        drop(self.page.start(async move {
            let (page, project_id) = (&this.page, this.project_id.as_str());
            run_session_toggle(
                &this.task.id,
                direction,
                Some(project_id),
                page,
                page,
                &IPC_ERROR_TEXTS,
                || {},
            )
            .await;
            page.others.resync_board_after_monitor_write(project_id);
        }));
    }

    fn toggle_automations(&self) {
        let this = self.clone();
        drop(self.page.start(async move {
            let windows: Rc<dyn TaskWindows> = Rc::new(this.page.clone());
            let spawn: Rc<dyn Spawn> = Rc::new(this.page.clone());
            let context = TaskAutomationsContext {
                writes: &this.page,
                windows: &windows,
                spawn: &spawn,
                toasts: &this.page,
                texts: &IPC_ERROR_TEXTS,
            };
            toggle_task_automations(&this.task, Some(&this.project_id), context).await;
        }));
    }

    fn move_refusal(
        &self,
        lane_id: &str,
        workflow: Option<&BoardWorkflow>,
        is_stopped: bool,
        from_role: Option<SwimlaneRole>,
    ) -> Option<String> {
        let target = self.lane(lane_id).map(|lane| MoveTarget {
            id: &lane.id,
            role: lane_role(lane),
        });
        board_move_refusal(workflow, &self.task, target, is_stopped, from_role)
    }
}

/// `view_task` and `task` are one card: the task of a planned card is not there yet, and it has no menu.
#[component]
pub fn WorkflowCardMenu(
    view_task: Rc<WorkflowViewTask>,
    task: Shared<Task>,
    position: Pointer,
    onclose: Callback<()>,
    #[props(default)] onopenonboard: Option<EventHandler<Rc<WorkflowViewTask>>>,
    ondelete: EventHandler<TaskToDelete>,
) -> Element {
    let app = use_workflows_app();
    let page = app.board.clone();
    let project_id = view_task.project_id.clone();
    let task_id = task.id.clone();
    let on_this_board = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    })
    .is_some_and(|open| open == project_id);
    let mut elsewhere = use_signal(|| None::<Elsewhere>);
    let board = use_store(page.board.store(), |state| {
        (state.tasks.clone(), state.swimlanes.clone())
    });
    let open_project_boards = use_store(page.projects.store(), ProjectsState::open_project_boards);
    let entries = use_store(page.workflows.store(), |state| state.entries.clone());
    // The model of the task as the canvas has it: only its session counts here.
    let view = use_task_card_view_model(&task);
    let life = use_life();
    use_effect_on((on_this_board, project_id.clone(), task_id.clone()), {
        let page = page.clone();
        move |(on_this_board, project_id, task_id)| {
            if *on_this_board {
                return;
            }
            let read = page.ask(monitor::GetTaskDetail {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
            });
            let life = life.clone();
            drop(page.start(async move {
                if let Ok(Some(bundle)) = read.await
                    && !life.is_over()
                {
                    let swimlanes = bundle.swimlanes.into_iter().map(Shared::new).collect();
                    elsewhere.set(Some(Elsewhere {
                        task: Shared::new(bundle.task),
                        swimlanes: Shared::new(swimlanes),
                        boards: bundle.boards,
                    }));
                }
            }));
        }
    });
    let shown = if on_this_board {
        let (tasks, swimlanes) = board;
        let live = tasks.iter().find(|live| live.id == task_id).cloned();
        Some((live.unwrap_or(task), swimlanes, open_project_boards))
    } else {
        elsewhere().map(|elsewhere| (elsewhere.task, elsewhere.swimlanes, elsewhere.boards))
    };
    let Some((task, swimlanes, boards)) = shown else {
        return VNode::empty();
    };

    // A task's workflow is judged by the list of its home project, which can be another one.
    let home = task
        .workflow_project_id
        .clone()
        .unwrap_or_else(|| project_id.clone());
    let home_list: Vec<WorkflowSummary> = entries
        .iter()
        .filter(|entry| entry.home_project_id == home)
        .map(|entry| entry.summary.clone())
        .collect();
    let workflow = board_workflow_of(&home_list, &IndexMap::new(), &task, Some(&home));
    let menu = MenuTask {
        page: page.clone(),
        task: task.clone(),
        project_id: project_id.clone(),
        swimlanes: swimlanes.clone(),
        boards: boards.clone(),
    };
    let from_role = menu
        .lane(&task.swimlane_id)
        .and_then(|lane| lane_role(lane));
    let is_stopped = task_stopped_now(&task.id, from_role, &page);
    let session_toggle = session_toggle_row_for(&view.display_state, from_role, &task).map(|row| {
        let menu = menu.clone();
        let ontoggle = EventHandler::new(move |direction| menu.toggle_session(direction));
        MenuSessionToggle { row, ontoggle }
    });
    let ontoggleautomations = offers_automations_switch(&task, workflow.is_some()).then(|| {
        let menu = menu.clone();
        EventHandler::new(move |()| menu.toggle_automations())
    });
    let send_away = send_away_refusal(workflow.as_ref(), task.display_id, is_stopped)
        .unwrap_or_else(|| remove_first(task.display_id));
    let navigation_item = onopenonboard.map(|onopenonboard| {
        rsx! {
            OpenOnBoardItem {
                onopen: move |()| {
                    onopenonboard.call(view_task.clone());
                    onclose.call(());
                },
            }
        }
    });
    let open_here = {
        let app = app.clone();
        let (project_id, task_id) = (project_id.clone(), task_id.clone());
        move |initial_edit: bool| {
            request_workflows_detail(&app, &project_id, &task_id, initial_edit)
        }
    };
    rsx! {
        TaskContextMenu {
            test_id: "workflow-card-menu",
            position,
            task: task.clone(),
            swimlanes,
            boards,
            navigation_item,
            session_toggle,
            ontoggleautomations,
            move_refusal: Callback::new({
                let menu = menu.clone();
                move |lane_id: String| {
                    menu.move_refusal(&lane_id, workflow.as_ref(), is_stopped, from_role)
                }
            }),
            send_away_refusal: Some(send_away),
            onedit: {
                let open_here = open_here.clone();
                move |()| open_here(true)
            },
            onshowchanges: move |()| {
                app.board.sessions.toggle_changes_open(&task_id);
                open_here(false);
            },
            onmoveto: move |swimlane_id| menu.move_to(swimlane_id, on_this_board),
            // Both rows are refused for a card of a workflow.
            onsendtobacklog: |()| {},
            onarchive: |()| {},
            ondelete: move |()| {
                ondelete
                    .call(TaskToDelete {
                        task: task.clone(),
                        project_id: project_id.clone(),
                    });
            },
            onclose,
        }
    }
}

fn remove_first(display_id: Number) -> String {
    t!(
        "Remove #{displayId} from its workflow first.",
        displayId = display_id.get()
    )
}

#[component]
fn OpenOnBoardItem(onopen: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onopen.call(()),
            class: "w-full px-3 py-1.5 text-sm text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center gap-2 cursor-pointer",
            "data-testid": "workflow-card-menu-open-on-board",
            Icon { icon: EXTERNAL_LINK, size: 14.0, class: "text-fg-faint" }
            {t!("Open on board")}
        }
    }
}
