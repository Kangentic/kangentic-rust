//! The menu of a session in the monitor: that of a task's card on the board, for a task of any project.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BacklogDemoteInput, BoardName, ConfigPatch, MonitorSessionRow, Swimlane, SwimlaneRole, Task,
    TaskMoveInput,
};
use kangentic_ui_board::board_page::{IPC_ERROR_TEXTS, lane_role};
use kangentic_ui_board::task_menus::delete_task_dialog::DeleteTaskDialog;
use kangentic_ui_board::task_menus::send_to_backlog_dialog::SendToBacklogDialog;
use kangentic_ui_board::task_menus::task_context_menu::{MenuSessionToggle, TaskContextMenu};
use kangentic_ui_common::Portal;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;
use kangentic_ui_common::page;
use kangentic_ui_hooks::ipc_error::{as_sentence, describe_ipc_error, ipc_error_was_reported};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{EXTERNAL_LINK, SQUARE_TERMINAL};
use kangentic_ui_stores::toasts::{Callback as ToastCallback, NewToast};
use kangentic_ui_stores_board::screen::{Life, SESSIONS, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Rows, Running, Shared, lanes_on_same_board, rows};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::tasks::open_task_from_notification::TaskWindows;
use kangentic_ui_utils_text::tasks::send_to_backlog_confirm::send_to_backlog_asks_first;
use kangentic_ui_utils_text::tasks::session_toggle::{
    SessionToggleDirection, run_session_toggle, session_toggle_row_for,
};
use kangentic_ui_utils_text::tasks::task_automations::{
    TaskAutomationsContext, offers_automations_switch, toggle_task_automations,
};
use kangentic_window_api::messages::{backlog, monitor, tasks};
use serde_json::{Map, json};

use crate::monitor::monitor_view_model::MonitorRow;
use crate::monitor::resync_board_after_monitor_write::resync_board_after_monitor_write;
use crate::monitor::use_monitor_detail_ownership::request_monitor_detail;
use crate::terminal_panel::task_display_state;
use crate::terminals_page::{TerminalsPage, use_terminals_page};

/// The task of a row, as its project has it.
#[derive(Clone, PartialEq)]
struct Resolved {
    task: Shared<Task>,
    swimlanes: Rows<Swimlane>,
    boards: Vec<BoardName>,
}

/// What the menu asks before it does it. The menu is gone while it asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingConfirm {
    Delete,
    Backlog,
}

/// What the menu does to the task of a row. It goes on when the menu is closed.
#[derive(Clone)]
struct RowWrites {
    page: TerminalsPage,
    row: MonitorRow,
}

impl RowWrites {
    fn refresh_rows(&self) {
        drop(self.page.monitor().load_snapshot());
    }

    fn resync_board(&self) {
        resync_board_after_monitor_write(&self.page, &self.row.project_id);
    }

    fn toast_failure(&self, title: String, error: &CaughtError) {
        let message = t!(
            "\"{taskTitle}\": {reason}",
            taskTitle = self.row.task_title.as_str(),
            reason = as_sentence(&describe_ipc_error(error, None))
        );
        let mut toast = NewToast::timed(ToastVariant::Warning, title, message);
        toast.reported = ipc_error_was_reported(error);
        let (page, row) = (self.page.clone(), self.row.clone());
        toast.on_open = Some(ToastCallback::new(move || {
            page.open_task(&row.project_id, &row.task_id);
        }));
        self.page.toasts.add_toast(toast);
    }

    /// `write` is under way. Whether it works or not, the board is brought up to date.
    fn run<T: 'static>(&self, title: fn() -> String, write: Running<Result<T, CaughtError>>) {
        let this = self.clone();
        drop(self.page.start(async move {
            match write.await {
                Ok(_) => this.refresh_rows(),
                Err(error) => this.toast_failure(title(), &error),
            }
            this.resync_board();
        }));
    }

    fn delete(&self) {
        let deleted = self.page.ask(tasks::Delete {
            id: self.row.task_id.clone(),
            project_id: Some(self.row.project_id.clone()),
        });
        self.run(|| t!("Couldn't delete task"), deleted);
    }

    fn send_to_backlog(&self) {
        let demoted = self.page.ask(backlog::Demote {
            input: BacklogDemoteInput {
                task_id: self.row.task_id.clone(),
                priority: None,
                labels: None,
            },
            project_id: Some(self.row.project_id.clone()),
        });
        self.run(|| t!("Couldn't send task to backlog"), demoted);
    }

    fn move_to(&self, title: fn() -> String, target_swimlane_id: String) {
        let moved = self.page.ask(tasks::Move {
            input: TaskMoveInput {
                task_id: self.row.task_id.clone(),
                target_swimlane_id,
                target_position: None,
            },
            project_id: Some(self.row.project_id.clone()),
        });
        self.run(title, moved);
    }

    fn toggle_session(&self, direction: SessionToggleDirection) {
        let this = self.clone();
        drop(self.page.start(async move {
            let page = &*this.page;
            run_session_toggle(
                &this.row.task_id,
                direction,
                Some(&this.row.project_id),
                page,
                page,
                &IPC_ERROR_TEXTS,
                || this.refresh_rows(),
            )
            .await;
            this.resync_board();
        }));
    }

    fn toggle_automations(&self, task: &Shared<Task>) {
        let (this, task) = (self.clone(), task.clone());
        drop(self.page.start(async move {
            let page = &*this.page;
            let windows: Rc<dyn TaskWindows> = Rc::new(page.clone());
            let spawn: Rc<dyn Spawn> = Rc::new(page.clone());
            let context = TaskAutomationsContext {
                writes: page,
                windows: &windows,
                spawn: &spawn,
                toasts: page,
                texts: &IPC_ERROR_TEXTS,
            };
            if toggle_task_automations(&task, Some(&this.row.project_id), context).await {
                this.refresh_rows();
            }
        }));
    }

    fn open_detail(&self, initial_edit: bool) {
        request_monitor_detail(
            &self.page,
            &self.row.project_id,
            &self.row.task_id,
            initial_edit,
        );
    }

    fn skips_confirm(&self) -> bool {
        self.page.configs.get().config.skip_delete_confirm
    }

    fn stop_asking(&self) {
        let patch = Map::from_iter([("skipDeleteConfirm".to_owned(), json!(true))]);
        drop(self.page.configs.update_config(ConfigPatch(patch)));
    }
}

/// The task of a row. `None` until its project has answered, and for good when it has no such task.
fn use_resolved(row: &MonitorSessionRow) -> Signal<Option<Resolved>> {
    let page = use_terminals_page();
    let screens = Screens::here();
    let mut resolved = use_signal(|| None);
    let of = (row.project_id.clone(), row.task_id.clone());
    use_effect_on(of, move |(project_id, task_id)| {
        let life = Life::default();
        let ends = life.clone().end_on_drop();
        let bundle = page.ask(monitor::GetTaskDetail {
            project_id: project_id.clone(),
            task_id: task_id.clone(),
        });
        drop(page.start(async move {
            // A row whose task cannot be read has no menu.
            let Ok(Some(bundle)) = bundle.await else {
                return;
            };
            if life.is_over() {
                return;
            }
            let _screens = screens.enter();
            resolved.set(Some(Resolved {
                task: Shared::new(bundle.task),
                swimlanes: Shared::new(rows(bundle.swimlanes)),
                boards: bundle.boards,
            }));
        }));
        ends
    });
    resolved
}

#[component]
fn OpenOnBoardItem(
    row: MonitorRow,
    onopenonboard: EventHandler<MonitorRow>,
    onclose: EventHandler<()>,
) -> Element {
    let is_command_terminal = row.is_command_terminal;
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| {
                onopenonboard.call(row.clone());
                onclose.call(());
            },
            class: "w-full px-3 py-1.5 text-sm text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center gap-2 cursor-pointer",
            "data-testid": "monitor-menu-open-on-board",
            if is_command_terminal {
                Icon { icon: SQUARE_TERMINAL, size: 14.0, class: "text-fg-faint" }
                {t!("Show in project")}
            } else {
                Icon { icon: EXTERNAL_LINK, size: 14.0, class: "text-fg-faint" }
                {t!("Open on board")}
            }
        }
    }
}

/// Asks before the task is deleted or leaves the board. It is drawn over the whole window.
#[component]
fn Confirm(
    of: PendingConfirm,
    title: String,
    onconfirm: EventHandler<bool>,
    oncancel: EventHandler<()>,
) -> Element {
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| rsx! {
                div {
                    ..portal,
                    if of == PendingConfirm::Delete {
                        DeleteTaskDialog { title: title.clone(), onconfirm, oncancel }
                    } else {
                        SendToBacklogDialog { title: title.clone(), onconfirm, oncancel }
                    }
                }
            },
        }
    }
}

#[component]
pub fn MonitorRowContextMenu(
    row: MonitorRow,
    position: Pointer,
    onopenonboard: EventHandler<MonitorRow>,
    onclose: EventHandler<()>,
) -> Element {
    let page = use_terminals_page();
    let resolved = use_resolved(&row);
    let mut pending = use_signal(|| None::<PendingConfirm>);
    let display_state = use_shown(&SESSIONS, row.task_id.clone(), |state, task_id| {
        task_display_state(state, task_id)
    });
    let open_on_board = rsx! {
        OpenOnBoardItem { row: row.clone(), onopenonboard, onclose }
    };
    if row.is_command_terminal {
        let (width, height) = page::window_size();
        return rsx! {
            div {
                class: "fixed z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[200px] overlay-popover-in",
                left: "{position.x.min(width - 220.0)}px",
                top: "{position.y.min(height - 100.0)}px",
                transform_origin: "top left",
                "data-dismissable-layer": "true",
                "data-testid": "monitor-row-menu",
                onmouseleave: move |_| onclose.call(()),
                {open_on_board}
            }
        };
    }
    let Some(Resolved {
        task,
        swimlanes,
        boards,
    }) = resolved()
    else {
        return VNode::empty();
    };
    let writes = RowWrites {
        page,
        row: row.clone(),
    };
    if let Some(confirm) = pending() {
        let confirmed = writes.clone();
        return rsx! {
            Confirm {
                of: confirm,
                title: task.title.clone(),
                onconfirm: move |dont_ask_again| {
                    if dont_ask_again {
                        confirmed.stop_asking();
                    }
                    pending.set(None);
                    match confirm {
                        PendingConfirm::Delete => confirmed.delete(),
                        PendingConfirm::Backlog => confirmed.send_to_backlog(),
                    }
                    onclose.call(());
                },
                oncancel: move |()| {
                    pending.set(None);
                    onclose.call(());
                },
            }
        };
    }
    let lane = swimlanes.iter().find(|lane| lane.id == task.swimlane_id);
    let lane_role_now = lane.and_then(|lane| lane_role(lane));
    let board_lanes = lanes_on_same_board(&swimlanes, &task.swimlane_id);
    let done_id = board_lanes
        .iter()
        .find(|lane| lane_role(lane) == Some(SwimlaneRole::Done))
        .map(|lane| lane.id.clone());
    let session_toggle =
        session_toggle_row_for(&display_state, lane_role_now, &task).map(|toggle| {
            let writes = writes.clone();
            MenuSessionToggle {
                row: toggle,
                ontoggle: EventHandler::new(move |direction| writes.toggle_session(direction)),
            }
        });
    let ontoggleautomations = offers_automations_switch(&task, row.workflow.is_some()).then(|| {
        let (writes, task) = (writes.clone(), task.clone());
        EventHandler::new(move |()| writes.toggle_automations(&task))
    });
    let (edited, changed, moved, demoted, archived, deleted) = (
        writes.clone(),
        writes.clone(),
        writes.clone(),
        writes.clone(),
        writes.clone(),
        writes,
    );
    let demoted_task = task.clone();
    rsx! {
        TaskContextMenu {
            test_id: "monitor-row-menu",
            position,
            task,
            swimlanes,
            boards,
            navigation_item: open_on_board,
            // The menu closes itself after each press, and must not take the question along.
            onclose: move |()| {
                if pending.peek().is_none() {
                    onclose.call(());
                }
            },
            session_toggle,
            ontoggleautomations,
            onedit: move |()| edited.open_detail(true),
            onshowchanges: move |()| {
                changed.page.sessions.toggle_changes_open(&changed.row.task_id);
                changed.open_detail(false);
            },
            onmoveto: move |lane_id| moved.move_to(|| t!("Couldn't move task"), lane_id),
            onsendtobacklog: move |()| {
                if send_to_backlog_asks_first(&demoted_task, demoted.skips_confirm()) {
                    pending.set(Some(PendingConfirm::Backlog));
                    return;
                }
                demoted.send_to_backlog();
                onclose.call(());
            },
            onarchive: move |()| {
                if let Some(done_id) = &done_id {
                    archived.move_to(|| t!("Couldn't archive task"), done_id.clone());
                }
            },
            ondelete: move |()| {
                if deleted.skips_confirm() {
                    deleted.delete();
                } else {
                    pending.set(Some(PendingConfirm::Delete));
                }
            },
        }
    }
}
