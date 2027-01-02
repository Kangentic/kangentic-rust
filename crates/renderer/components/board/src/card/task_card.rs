//! A task's card on the board: what it shows, its drag, its click and its menu.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BacklogDemoteInput, ConfigPatch, SwimlaneRole, Task, TaskMoveInput, TaskUnarchiveInput,
};
use kangentic_ui_common::page::stop;
use kangentic_ui_kit::drag::{DragItemOptions, MoveStyle, use_drag_item};
use kangentic_ui_stores::toasts::{Callback as ToastCallback, NewToast};
use kangentic_ui_stores_board::board::moved_to_board_message;
use kangentic_ui_stores_board::screen::Life;
use kangentic_ui_stores_board::window::{InProject, ToastVariant};
use kangentic_ui_stores_board::{Shared, lanes_on_same_board};
use kangentic_ui_utils_board::board::board_workflow::{BoardWorkflow, send_away_refusal};
use kangentic_ui_utils_board::board::task_progress::{SessionDisplayKind, opens_on_edit_form};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::tasks::open_task_from_notification::TaskWindows;
use kangentic_ui_utils_text::tasks::send_to_backlog_confirm::send_to_backlog_asks_first;
use kangentic_ui_utils_text::tasks::session_toggle::{
    SessionToggleDirection, run_session_toggle, session_toggle_row_for,
};
use kangentic_ui_utils_text::tasks::task_automations::{
    TaskAutomationsContext, offers_automations_switch, toggle_task_automations,
};
use kangentic_ui_utils_text::tasks::workflow_refusal::{
    board_workflow_now, refused_board_move, task_stopped_now,
};
use kangentic_window_api::messages::tasks;
use serde_json::{Map, json};

use crate::board_page::{BoardPage, IPC_ERROR_TEXTS, lane_role, use_board_page};
use crate::card::task_card_view::{
    TaskCardCompactBody, TaskCardViewModel, task_card_body, task_card_frame_class,
    use_task_card_view_model,
};
use crate::open::CompletedTab;
use crate::task_menus::archived_task_context_menu::ArchivedTaskContextMenu;
use crate::task_menus::delete_task_dialog::DeleteTaskDialog;
use crate::task_menus::send_to_backlog_dialog::SendToBacklogDialog;
use crate::task_menus::task_context_menu::{MenuSessionToggle, TaskContextMenu};
use crate::workflow::workflow_menu_items::OpenWorkflowMenuItem;
use crate::workflow::workflow_task_card_body::WorkflowTaskCardBody;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;

/// The role of the column a task is in, as the board has it now.
fn lane_role_now(page: &BoardPage, task: &Task) -> Option<SwimlaneRole> {
    let board = page.board.get();
    let lane = board
        .swimlanes
        .iter()
        .find(|lane| lane.id == task.swimlane_id)?;
    lane_role(lane)
}

fn skips_delete_confirm(page: &BoardPage) -> bool {
    page.configs.get().config.skip_delete_confirm
}

fn stop_asking(page: &BoardPage) {
    let patch = Map::from_iter([("skipDeleteConfirm".to_owned(), json!(true))]);
    drop(page.configs.update_config(ConfigPatch(patch)));
}

fn quoted(title: &str) -> String {
    format!("\"{title}\"")
}

fn send_to_backlog(page: &BoardPage, task: &Shared<Task>) {
    let (this, task) = (page.clone(), task.clone());
    drop(page.start(async move {
        let input = BacklogDemoteInput {
            task_id: task.id.clone(),
            priority: None,
            labels: None,
        };
        if this
            .backlog
            .demote_task(&input, InProject::Open)
            .await
            .is_err()
        {
            return;
        }
        this.toasts.add_toast(NewToast::timed(
            ToastVariant::Info,
            t!("Sent to backlog"),
            quoted(&task.title),
        ));
    }));
}

fn move_to(page: &BoardPage, task: &Shared<Task>, swimlane_id: String) {
    let (this, task) = (page.clone(), task.clone());
    drop(page.start(async move {
        let target_name = {
            let board = this.board.get();
            let lane = board.swimlanes.iter().find(|lane| lane.id == swimlane_id);
            lane.map(|lane| lane.name.clone())
        };
        let other_board_message = moved_to_board_message(
            &task.title,
            &task.swimlane_id,
            &swimlane_id,
            &this.board.get().swimlanes,
            &this.open_project_boards(),
        );
        let project_id = this.project_id();
        let input = TaskMoveInput {
            task_id: task.id.clone(),
            target_swimlane_id: swimlane_id,
            target_position: None,
        };
        let moved = this
            .board
            .move_task(input, false, InProject::from(project_id.clone()));
        moved.await;
        if this.board.get().pending_move_confirm.is_some() {
            return;
        }
        let message = other_board_message.unwrap_or_else(|| match target_name {
            Some(name) => t!(
                "\"{movedTaskTitle}\" is now in {targetName}.",
                movedTaskTitle = task.title.as_str(),
                targetName = name
            ),
            None => t!(
                "\"{movedTaskTitle}\" is now in column.",
                movedTaskTitle = task.title.as_str()
            ),
        });
        let mut toast = NewToast::timed(ToastVariant::Success, t!("Task moved"), message);
        toast.on_open = project_id.map(|project_id| {
            let page = this.clone();
            ToastCallback::new(move || page.open_task(&project_id, &task.id))
        });
        this.toasts.add_toast(toast);
    }));
}

fn archive(page: &BoardPage, task: &Shared<Task>) {
    let done_id = {
        let lanes = lanes_on_same_board(&page.board.get().swimlanes, &task.swimlane_id);
        let done = lanes
            .iter()
            .find(|lane| lane_role(lane) == Some(SwimlaneRole::Done));
        done.map(|lane| lane.id.clone())
    };
    let Some(target_swimlane_id) = done_id else {
        return;
    };
    let (this, task) = (page.clone(), task.clone());
    drop(page.start(async move {
        this.board.archive_task(&task.id);
        // Not the board's own move, which would ask first and draw the card on its way.
        let moved = this.ask(tasks::Move {
            input: TaskMoveInput {
                task_id: task.id.clone(),
                target_swimlane_id,
                target_position: None,
            },
            project_id: this.project_id(),
        });
        if moved.await.is_err() {
            return;
        }
        this.toasts.add_toast(NewToast::timed(
            ToastVariant::Info,
            t!("Task archived"),
            quoted(&task.title),
        ));
    }));
}

/// Ends the task's session and deletes the task. `deleted` runs when both worked.
fn delete(page: &BoardPage, task: &Shared<Task>, deleted: impl FnOnce() + 'static) {
    let (this, task_id) = (page.clone(), task.id.clone());
    drop(page.start(async move {
        let session = this
            .sessions
            .get()
            .session_by_task_id
            .get(&task_id)
            .cloned();
        if let Some(session) = session
            && this
                .session_replica
                .kill_session(&session.id)
                .await
                .is_err()
        {
            return;
        }
        if this.board.delete_task(&task_id).await.is_ok() {
            deleted();
        }
    }));
}

fn toggle_automations(page: &BoardPage, task: &Shared<Task>) {
    let (this, task) = (page.clone(), task.clone());
    drop(page.start(async move {
        let windows: Rc<dyn TaskWindows> = Rc::new(this.clone());
        let spawn: Rc<dyn Spawn> = Rc::new(this.clone());
        let context = TaskAutomationsContext {
            writes: &this,
            windows: &windows,
            spawn: &spawn,
            toasts: &this,
            texts: &IPC_ERROR_TEXTS,
        };
        toggle_task_automations(&task, this.project_id().as_deref(), context).await;
    }));
}

fn toggle_session(page: &BoardPage, task_id: &str, direction: SessionToggleDirection) {
    let (this, task_id) = (page.clone(), task_id.to_owned());
    drop(page.start(async move {
        let project_id = this.project_id();
        let texts = &IPC_ERROR_TEXTS;
        run_session_toggle(
            &task_id,
            direction,
            project_id.as_deref(),
            &this,
            &this,
            texts,
            || {},
        )
        .await;
        if let Some(project_id) = project_id {
            this.others.resync_board_after_monitor_write(&project_id);
        }
    }));
}

fn open_workflow(page: &BoardPage, workflow: &BoardWorkflow, task_id: &str) {
    let origin = page.others.current_workflow_origin();
    page.workflows_page.open_workflow(
        &workflow.home_project_id,
        &workflow.workflow_id,
        Some(task_id),
        origin,
    );
}

fn new_workflow(page: &BoardPage, task_id: &str) {
    let Some(project_id) = page.project_id() else {
        return;
    };
    let (this, task_id) = (page.clone(), task_id.to_owned());
    drop(page.start(async move {
        let origin = this.others.current_workflow_origin();
        let created = this.workflows.create_workflow(&project_id, Some(&task_id));
        if let Some(created) = created.await {
            this.workflows_page
                .open_workflow(&project_id, &created.id, None, origin);
        }
    }));
}

/// What a card shows over the board, apart from its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Changes,
    SendToBacklog,
    Delete,
}

#[component]
pub fn TaskCard(
    task: Shared<Task>,
    /// The card under the pointer in a drag.
    #[props(default)]
    is_drag_overlay: bool,
    /// The card of a finished task.
    #[props(default)]
    compact: bool,
    /// Hears the id of a finished task to delete.
    ondelete: Option<EventHandler<String>>,
) -> Element {
    let page = use_board_page();
    let view = use_task_card_view_model(&task);
    let mut options = DragItemOptions::sortable(task.id.as_str());
    options.kind = Some("task");
    options.move_style = MoveStyle::RestsTransformed;
    let item = use_drag_item(options);
    let mut menu_at = use_signal(|| None::<Pointer>);
    let mut dialog = use_signal(|| None::<Dialog>);
    let close_dialog = use_callback(move |()| dialog.set(None));
    // The card can go while its task is being deleted.
    let life = use_hook(Life::default);
    use_hook({
        let life = life.clone();
        move || Rc::new(life.end_on_drop())
    });

    let kind = SessionDisplayKind::from(&view.display_state);
    let is_archived = task.archived_at.as_ref().is_some_and(|at| !at.is_empty());
    let onclick = {
        let (page, task) = (page.clone(), task.clone());
        move |event: MouseEvent| {
            if is_drag_overlay {
                return;
            }
            stop(&event);
            let lane_role = lane_role_now(&page, &task);
            page.open_detail(&task.id, opens_on_edit_form(kind, lane_role, is_archived));
        }
    };
    let oncontextmenu = move |event: MouseEvent| {
        if is_drag_overlay || (compact && !is_archived) {
            return;
        }
        event.prevent_default();
        stop(&event);
        let at = event.client_coordinates();
        menu_at.set(Some(Pointer { x: at.x, y: at.y }));
    };
    let onclose = use_callback(move |()| menu_at.set(None));

    let density = view.card_density.clone();
    let shadow = if is_drag_overlay { "shadow-xl" } else { "" };
    let class = if compact {
        format!(
            "bg-surface-raised/60 border border-edge/50 rounded-md px-2.5 py-1.5 cursor-grab active:cursor-grabbing select-none hover:border-edge-input transition-colors {shadow}"
        )
    } else {
        let frame = task_card_frame_class(view.is_highlighted, view.title_mark.is_idle, &density);
        format!("{frame} cursor-grab active:cursor-grabbing select-none transition-colors {shadow}")
    };
    let menu = menu_at().map(|position| {
        if !compact {
            return live_menu(&page, &task, &view, position, onclose, dialog);
        }
        if !is_archived {
            return VNode::empty();
        }
        archived_menu(&page, &task, position, onclose, ondelete)
    });
    let shown_dialog = match dialog() {
        None => VNode::empty(),
        Some(Dialog::Changes) => page.others.task_changes_dialog(task.clone(), close_dialog),
        Some(Dialog::SendToBacklog) => {
            let (page, task) = (page.clone(), task.clone());
            rsx! {
                SendToBacklogDialog {
                    title: task.title.clone(),
                    onconfirm: move |dont_ask_again| {
                        if dont_ask_again {
                            stop_asking(&page);
                        }
                        dialog.set(None);
                        send_to_backlog(&page, &task);
                    },
                    oncancel: close_dialog,
                }
            }
        }
        Some(Dialog::Delete) => {
            let (page, task) = (page.clone(), task.clone());
            rsx! {
                DeleteTaskDialog {
                    title: task.title.clone(),
                    onconfirm: move |dont_ask_again| {
                        if dont_ask_again {
                            stop_asking(&page);
                        }
                        let life = life.clone();
                        delete(&page, &task, move || {
                            if !life.is_over() {
                                dialog.set(None);
                            }
                        });
                    },
                    oncancel: close_dialog,
                }
            }
        }
    };
    rsx! {
        div {
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            contain: "layout style paint",
            onclick,
            oncontextmenu,
            "data-task-id": task.id.clone(),
            class,
            ..item.whole(),
            if compact {
                TaskCardCompactBody { task: task.clone(), view: view.clone() }
            } else if task.workflow_id.as_ref().is_some_and(|id| !id.is_empty()) {
                WorkflowTaskCardBody { task: task.clone(), view: view.clone(), density, interactive: !is_drag_overlay }
            } else {
                {task_card_body(task.clone(), view.clone(), density, false, None, false)}
            }
        }
        {menu}
        {shown_dialog}
    }
}

fn archived_menu(
    page: &BoardPage,
    task: &Shared<Task>,
    position: Pointer,
    onclose: Callback<()>,
    ondelete: Option<EventHandler<String>>,
) -> Element {
    let act = |run: fn(&BoardPage, &str)| {
        let (page, task) = (page.clone(), task.clone());
        move |()| run(&page, &task.id)
    };
    let restore = {
        let (page, task) = (page.clone(), task.clone());
        move |target_swimlane_id| {
            drop(page.board.unarchive_task(TaskUnarchiveInput {
                id: task.id.clone(),
                target_swimlane_id,
                position: None,
            }));
        }
    };
    let task_id = task.id.clone();
    rsx! {
        ArchivedTaskContextMenu {
            position,
            task: task.clone(),
            swimlanes: lanes_on_same_board(&page.board.get().swimlanes, &task.swimlane_id),
            onopen: act(|page, task_id| page.open_detail(task_id, false)),
            onviewconversation: act(|page, task_id| page.others.open_completed_task(task_id, CompletedTab::Conversation)),
            onshowchanges: act(|page, task_id| page.others.open_completed_task(task_id, CompletedTab::Changes)),
            onrestoreto: restore,
            ondelete: move |()| {
                if let Some(ondelete) = ondelete {
                    ondelete.call(task_id.clone());
                }
            },
            onclose,
        }
    }
}

fn live_menu(
    page: &BoardPage,
    task: &Shared<Task>,
    view: &TaskCardViewModel,
    position: Pointer,
    onclose: Callback<()>,
    mut dialog: Signal<Option<Dialog>>,
) -> Element {
    let lane_role = lane_role_now(page, task);
    let in_workflow = task.workflow_id.as_ref().is_some_and(|id| !id.is_empty());
    let workflow = if in_workflow {
        board_workflow_now(task, page)
    } else {
        None
    };
    let offers_new_workflow =
        !in_workflow && task.archived_at.is_none() && lane_role == Some(SwimlaneRole::Todo);
    let is_stopped = task_stopped_now(&task.id, lane_role, page);
    let act = |run: fn(&BoardPage, &Shared<Task>)| {
        let (page, task) = (page.clone(), task.clone());
        move |()| run(&page, &task)
    };
    let session_toggle = session_toggle_row_for(&view.display_state, lane_role, task).map(|row| {
        let (page, task_id) = (page.clone(), task.id.clone());
        let ontoggle =
            EventHandler::new(move |direction| toggle_session(&page, &task_id, direction));
        MenuSessionToggle { row, ontoggle }
    });
    let navigation_item = workflow.clone().map(|workflow| {
        let (page, task_id) = (page.clone(), task.id.clone());
        let opened = workflow.clone();
        rsx! {
            OpenWorkflowMenuItem {
                workflow,
                onopen: move |()| open_workflow(&page, &opened, &task_id),
                onclose,
            }
        }
    });
    let move_refusal = workflow.as_ref().map(|_| {
        let (page, task) = (page.clone(), task.clone());
        let board = page.board.get();
        let lanes: Vec<_> = board
            .swimlanes
            .iter()
            .map(|lane| (**lane).clone())
            .collect();
        Callback::new(move |lane_id: String| refused_board_move(&task, &lane_id, &lanes, &page))
    });
    let onmoveto = {
        let (page, task) = (page.clone(), task.clone());
        move |swimlane_id| move_to(&page, &task, swimlane_id)
    };
    let onsendtobacklog = {
        let (page, task) = (page.clone(), task.clone());
        move |()| {
            onclose.call(());
            if send_to_backlog_asks_first(&task, skips_delete_confirm(&page)) {
                dialog.set(Some(Dialog::SendToBacklog));
            } else {
                send_to_backlog(&page, &task);
            }
        }
    };
    let ondelete = {
        let (page, task) = (page.clone(), task.clone());
        move |()| {
            onclose.call(());
            if skips_delete_confirm(&page) {
                delete(&page, &task, || {});
            } else {
                dialog.set(Some(Dialog::Delete));
            }
        }
    };
    let ontoggleautomations = offers_automations_switch(task, workflow.is_some())
        .then(|| EventHandler::new(act(toggle_automations)));
    let onnewworkflow = offers_new_workflow
        .then(|| EventHandler::new(act(|page, task| new_workflow(page, &task.id))));
    rsx! {
        TaskContextMenu {
            position,
            task: task.clone(),
            swimlanes: page.board.get().swimlanes.clone(),
            boards: page.open_project_boards(),
            navigation_item,
            ontoggleautomations,
            session_toggle,
            move_refusal,
            send_away_refusal: send_away_refusal(workflow.as_ref(), task.display_id, is_stopped),
            onnewworkflow,
            onedit: act(|page, task| page.open_detail(&task.id, true)),
            onshowchanges: move |()| dialog.set(Some(Dialog::Changes)),
            onmoveto,
            onsendtobacklog,
            onarchive: act(archive),
            ondelete,
            onclose,
        }
    }
}
