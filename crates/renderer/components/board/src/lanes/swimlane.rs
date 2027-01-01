//! A column of the board with its cards.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Swimlane as Lane, SwimlaneRole, Task};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::marks::swimlane_icons::SwimlaneIcon;
use kangentic_ui_common::page::stop;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{Direction, DragId, DragItemOptions, SortableList, use_drag_item};
use kangentic_ui_kit::icon::{CLIPBOARD_PLUS, GRIP_VERTICAL};
use kangentic_ui_stores_board::{Rows, Shared};

use crate::board_page::{lane_role, use_board_page};
use crate::card::task_card::TaskCard;
use crate::first_cards::cards_to_draw;
use crate::lanes::column_automations::{
    ColumnHeaderTip, column_header_tip, use_column_automation_sentence,
};
use crate::lanes::column_header_menu::ColumnHeaderMenu;

#[component]
pub fn Swimlane(
    swimlane: Shared<Lane>,
    tasks: Rows<Task>,
    /// What the grip takes to drag the column. A column that stays in its place has none.
    drag_handle: Option<Vec<Attribute>>,
) -> Element {
    let page = use_board_page();
    let mut shows_new_task = use_signal(|| false);
    let close_new_task = use_callback(move |()| shows_new_task.set(false));
    let mut options = DragItemOptions::target(swimlane.id.as_str());
    options.kind = Some("swimlane");
    let list = use_drag_item(options);
    let sentence = use_column_automation_sentence(&swimlane.id);
    let tip = column_header_tip(swimlane.description.as_deref(), sentence);

    let is_ghost = swimlane.is_ghost;
    let new_task =
        shows_new_task().then(|| page.others.new_task_dialog(&swimlane.id, close_new_task));
    rsx! {
        Tooltip {
            label: if is_ghost { t!("Removed from team config. Move tasks to continue.") } else { String::new() },
            draw: move |lane_tip: Vec<Attribute>| {
                let is_system = swimlane.role.is_some();
                let ghost = if is_ghost {
                    "opacity-50 border-2 border-dashed border-fg-disabled"
                } else {
                    ""
                };
                let ring = if is_system { "ring-1 ring-edge/50" } else { "" };
                let ground = if is_system { "bg-surface-raised/70" } else { "bg-surface-raised/50" };
                let drop_color = (!swimlane.color.is_empty())
                    .then(|| format!("--drop-color: {};", swimlane.color));
                let items: Vec<DragId> = tasks.iter().map(|task| task.id.as_str().into()).collect();
                rsx! {
                    div {
                        "data-testid": "swimlane",
                        "data-swimlane-name": swimlane.name.clone(),
                        "data-swimlane-id": swimlane.id.clone(),
                        class: "w-full h-full flex flex-col rounded-lg overflow-clip {ghost} {ring} {ground}",
                        style: drop_color,
                        ..lane_tip,
                        div { class: "h-0.5 rounded-t-lg", background_color: swimlane.color.clone() }
                        Header {
                            swimlane: swimlane.clone(),
                            count: tasks.len(),
                            tip: tip.clone(),
                            drag_handle: drag_handle.clone().filter(|_| !is_ghost),
                        }
                        div {
                            "data-swimlane-task-list": swimlane.id.clone(),
                            class: "relative flex-1 overflow-y-auto p-2 space-y-2 min-h-[100px] transition-colors",
                            ..list.node(),
                            div { "data-drop-slot": "true", "aria-hidden": "true", class: "drop-slot" }
                            SortableList { items, direction: Direction::Vertical,
                                for task in tasks.iter().take(cards_to_draw(tasks.len())) {
                                    TaskCard { key: "{task.id}", task: task.clone() }
                                }
                            }
                        }
                        if !is_ghost && lane_role(&swimlane) == Some(SwimlaneRole::Todo) {
                            button {
                                r#type: "button",
                                onclick: move |_| shows_new_task.set(true),
                                class: "flex items-center gap-1.5 px-3 py-2.5 border-t border-dashed border-edge/40 text-sm text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover/30 transition-colors w-full text-left cursor-pointer",
                                "data-testid": "swimlane-add-task",
                                Icon { icon: CLIPBOARD_PLUS, size: 16.0 }
                                {t!("Add task")}
                            }
                        }
                        if is_ghost {
                            div { class: "px-3 py-2 border-t border-edge/50",
                                span { class: "text-xs text-fg-disabled italic", {t!("Removed from team config")} }
                            }
                        }
                        {new_task.clone()}
                    }
                }
            },
        }
    }
}

#[component]
fn Header(
    swimlane: Shared<Lane>,
    count: usize,
    tip: ColumnHeaderTip,
    drag_handle: Option<Vec<Attribute>>,
) -> Element {
    let page = use_board_page();
    let name_tone = if swimlane.role.is_some() {
        "text-fg"
    } else {
        "text-fg-secondary"
    };
    rsx! {
        Tooltip {
            label: tip.label,
            detail: tip.detail,
            draw: move |tip: Vec<Attribute>| {
                let (page, swimlane_id) = (page.clone(), swimlane.id.clone());
                rsx! {
                    div {
                        class: "px-3 py-2 flex items-center gap-2 border-b border-edge/50 w-full text-left hover:bg-surface-hover/30 transition-colors cursor-pointer select-none",
                        onclick: move |_| {
                            page.board.set(|state| state.open_board_manager(Some(&swimlane_id)));
                        },
                        "data-no-dismiss": "true",
                        "data-testid": "swimlane-header",
                        "data-lane-header": "",
                        ..tip,
                        if let Some(handle) = drag_handle.clone() {
                            Grip { name: swimlane.name.clone(), handle }
                        }
                        SwimlaneIcon {
                            swimlane: Lane::clone(&swimlane),
                            size: 16.0,
                            dot_class: "w-2.5 h-2.5 rounded-full flex-shrink-0",
                        }
                        div { class: "flex items-center gap-2 flex-1 min-w-0",
                            span { class: "text-sm font-medium truncate min-w-0 {name_tone}", {swimlane.name.clone()} }
                            span { class: "contents", "data-lane-count": "",
                                CountBadge {
                                    count,
                                    variant: CountBadgeVariant::Tinted,
                                    size: CountBadgeSize::Pill,
                                    class: "shrink-0 text-fg-muted",
                                    test_id: "swimlane-task-count",
                                }
                            }
                        }
                        ColumnHeaderMenu { swimlane_id: swimlane.id.clone() }
                    }
                }
            },
        }
    }
}

#[component]
fn Grip(name: String, handle: Vec<Attribute>) -> Element {
    rsx! {
        Tooltip {
            label: t!("Drag to reorder"),
            draw: move |tip: Vec<Attribute>| rsx! {
                div {
                    onclick: move |event: MouseEvent| stop(&event),
                    "aria-label": t!("Reorder {columnName} column", columnName = name.as_str()),
                    "data-testid": "column-drag-handle",
                    class: "text-fg-disabled hover:text-fg-muted cursor-grab active:cursor-grabbing transition-colors -ml-1",
                    ..handle.clone(),
                    ..tip,
                    Icon { icon: GRIP_VERTICAL, size: 14.0 }
                }
            },
        }
    }
}
