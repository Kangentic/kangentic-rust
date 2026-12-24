//! The Done column: a place to drop a card, and the tasks that were finished last.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{ConfigPatch, Swimlane, Task};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::swimlane_icons::SwimlaneIcon;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{Direction, DragId, DragItemOptions, SortableList, use_drag_item};
use kangentic_ui_kit::icon::{ARROW_DOWN_TO_LINE, CLIPBOARD_LIST, MAXIMIZE_2, WORKFLOW};
use kangentic_ui_stores_board::board::ARCHIVED_PREVIEW_LIMIT;
use kangentic_ui_stores_board::screen::{BOARD, use_shown};
use kangentic_ui_stores_board::{Rows, Shared};
use serde_json::{Map, json};

use crate::board_page::use_board_page;
use crate::column_header_menu::ColumnHeaderMenu;
use crate::open::CompletedTasksDialog;
use crate::task_card::TaskCard;

/// The workflow that took over from a finished task.
#[component]
fn SupersededLine(task_id: String) -> Element {
    let page = use_board_page();
    let superseder = use_store(page.workflows.store(), move |state| {
        state.superseded_by.get(&task_id).cloned()
    });
    let Some(superseder) = superseder else {
        return VNode::empty();
    };
    rsx! {
        div {
            class: "mt-1.5 flex items-center gap-1.5 min-w-0 text-xs text-fg-faint",
            "data-testid": "superseded-line",
            Icon {
                icon: WORKFLOW,
                size: 12.0,
                stroke_width: 2.0,
                class: "flex-shrink-0",
                style: "color: {page.others.workflow_color(superseder.color_slot)};",
            }
            span { class: "truncate",
                {t!("Superseded by {workflowTitle}", workflowTitle = superseder.title.as_str())}
            }
        }
    }
}

#[component]
pub fn DoneSwimlane(swimlane: Shared<Swimlane>, tasks: Rows<Task>) -> Element {
    let page = use_board_page();
    let mut pending_delete = use_signal(|| None::<String>);
    let mut shows_completed = use_signal(|| false);
    let (archived_tasks, archived_total, recently_archived) = use_shown(&BOARD, (), |state, ()| {
        (
            state.archived_tasks.clone(),
            state.archived_total_count,
            state.recently_archived_id.clone(),
        )
    });
    let mut options = DragItemOptions::target(swimlane.id.as_str());
    options.kind = Some("swimlane");
    let zone = use_drag_item(options);

    let ondelete = use_callback({
        let page = page.clone();
        move |task_id: String| {
            if page.configs.get().config.skip_delete_confirm {
                drop(page.board.delete_archived_task(&task_id));
            } else {
                pending_delete.set(Some(task_id));
            }
        }
    });
    let confirm = {
        let page = page.clone();
        move |dont_ask_again: bool| {
            if let Some(task_id) = pending_delete.take() {
                drop(page.board.delete_archived_task(&task_id));
                if dont_ask_again {
                    let patch = Map::from_iter([("skipDeleteConfirm".to_owned(), json!(true))]);
                    drop(page.configs.update_config(ConfigPatch(patch)));
                }
            }
        }
    };
    let clear_recent = {
        let page = page.clone();
        move || {
            page.board.set(|state| state.clear_recently_archived());
        }
    };

    let is_over = zone.is_over();
    let has_archived = archived_total.get() > 0.0;
    let items: Vec<DragId> = tasks.iter().map(|task| task.id.as_str().into()).collect();
    let zone_look = if is_over {
        "drop-zone-active"
    } else {
        "border-2 border-dashed border-edge/50 text-fg-disabled"
    };
    let zone_style = is_over.then(|| format!("--drop-color: {0}; color: {0};", swimlane.color));
    let completed_look = if has_archived {
        "border-edge/30 bg-surface-hover/20 hover:bg-surface-hover/40 hover:border-edge/50 cursor-pointer group"
    } else {
        "border-transparent"
    };
    let previews = archived_tasks.iter().take(ARCHIVED_PREVIEW_LIMIT as usize);
    let completed_dialog = shows_completed().then(|| {
        page.others.completed_tasks_dialog(CompletedTasksDialog {
            onclose: EventHandler::new(move |()| shows_completed.set(false)),
        })
    });
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count is a small whole number"
    )]
    let total = archived_total.get() as usize;
    rsx! {
        div {
            "data-testid": "swimlane",
            "data-swimlane-name": swimlane.name.clone(),
            class: "w-full h-full flex flex-col rounded-lg overflow-clip bg-surface-raised/70 ring-1 ring-edge/50",
            div { class: "h-0.5 rounded-t-lg", background_color: swimlane.color.clone() }
            Header { swimlane: swimlane.clone(), count: tasks.len() }
            div { class: "p-2 flex-shrink-0",
                div {
                    "data-done-drop-zone": "true",
                    class: "rounded-lg p-4 text-center min-h-[180px] flex items-center justify-center {zone_look}",
                    style: zone_style,
                    ..zone.node(),
                    div { class: "relative z-10 w-full",
                        SortableList { items, direction: Direction::Vertical,
                            if tasks.is_empty() {
                                div { class: "flex flex-col items-center gap-1.5",
                                    Icon { icon: ARROW_DOWN_TO_LINE, size: 20.0, class: "opacity-50" }
                                    span { class: "text-xs", {t!("Drop here to complete")} }
                                }
                            } else {
                                div { class: "space-y-2 w-full",
                                    for task in tasks.iter() {
                                        TaskCard { key: "{task.id}", task: task.clone() }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "flex-1 min-h-0 flex flex-col gap-1 px-2 py-2 border-t border-edge/50",
                button {
                    r#type: "button",
                    onclick: move |_| {
                        if has_archived {
                            shows_completed.set(true);
                        }
                    },
                    disabled: !has_archived,
                    class: "py-2 px-2.5 flex-shrink-0 flex items-center justify-between rounded-md transition-colors w-full text-left border {completed_look}",
                    "data-testid": "expand-completed-btn",
                    "data-done-completed-header": "true",
                    span { class: "flex items-center gap-1.5 text-sm font-medium text-fg-muted",
                        Icon { icon: CLIPBOARD_LIST, size: 14.0 }
                        {t!("Completed ({archivedTotalCount})", archivedTotalCount = archived_total.to_string())}
                    }
                    if has_archived {
                        Icon {
                            icon: MAXIMIZE_2,
                            size: 14.0,
                            class: "text-fg-disabled group-hover:text-fg-muted transition-colors",
                        }
                    }
                }
                div { class: "flex-1 min-h-0 overflow-y-auto space-y-1",
                    for task in previews {
                        // Another key once it has grown in, as the original draws another element then.
                        if recently_archived.as_ref() == Some(&task.id) {
                            div {
                                key: "{task.id}-grows",
                                class: "grow-in",
                                onanimationend: {
                                    let clear_recent = clear_recent.clone();
                                    move |_| clear_recent()
                                },
                                TaskCard { task: task.clone(), compact: true, ondelete }
                                SupersededLine { task_id: task.id.clone() }
                            }
                        } else {
                            div { key: "{task.id}",
                                TaskCard { task: task.clone(), compact: true, ondelete }
                                SupersededLine { task_id: task.id.clone() }
                            }
                        }
                    }
                    if !has_archived {
                        div { class: "text-xs text-fg-disabled text-center py-3", {t!("No completed tasks yet")} }
                    }
                    if has_archived {
                        button {
                            r#type: "button",
                            onclick: move |_| shows_completed.set(true),
                            class: "w-full rounded-md px-2.5 py-2 transition-colors flex items-center gap-2 justify-center border border-edge/50 hover:border-edge-input bg-surface-hover/30 hover:bg-surface-hover/60 text-fg-muted hover:text-fg-secondary",
                            "data-testid": "view-all-completed",
                            Icon { icon: MAXIMIZE_2, size: 14.0 }
                            span { class: "text-sm", {t!("View all")} }
                            CountBadge {
                                count: total,
                                variant: CountBadgeVariant::Tinted,
                                size: CountBadgeSize::Pill,
                                test_id: "view-all-completed-count",
                            }
                        }
                    }
                }
            }
            if pending_delete.read().is_some() {
                ConfirmDialog {
                    title: t!("Delete completed task"),
                    message: rsx! {
                        p { {t!("This will permanently delete the task, its session history, and any associated worktree.")} }
                        p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
                    },
                    confirm_label: t!("Delete"),
                    variant: ConfirmVariant::Danger,
                    show_dont_ask_again: true,
                    onconfirm: confirm,
                    oncancel: move |()| pending_delete.set(None),
                }
            }
            {completed_dialog}
        }
    }
}

#[component]
fn Header(swimlane: Shared<Swimlane>, count: usize) -> Element {
    let page = use_board_page();
    rsx! {
        Tooltip {
            label: swimlane.description.clone().unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| {
                let (page, swimlane_id) = (page.clone(), swimlane.id.clone());
                rsx! {
                    div {
                        class: "px-3 py-2 flex items-center gap-2 border-b border-edge/50 w-full text-left",
                        ..tip,
                        SwimlaneIcon {
                            swimlane: Swimlane::clone(&swimlane),
                            size: 14.0,
                            dot_class: "w-2.5 h-2.5 rounded-full flex-shrink-0",
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                page.board.set(|state| state.open_board_manager(Some(&swimlane_id)));
                            },
                            class: "flex items-center gap-2 flex-1 min-w-0 rounded hover:bg-surface-hover/30 transition-colors",
                            span { class: "text-sm font-medium truncate text-fg", {swimlane.name.clone()} }
                            CountBadge {
                                count,
                                variant: CountBadgeVariant::Tinted,
                                size: CountBadgeSize::Pill,
                                class: "shrink-0 text-fg-muted",
                                test_id: "swimlane-task-count",
                            }
                        }
                        ColumnHeaderMenu { swimlane_id: swimlane.id.clone() }
                    }
                }
            },
        }
    }
}
