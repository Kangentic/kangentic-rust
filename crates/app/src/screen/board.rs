//! The columns and their cards, in the look of the original's board. `join-board` puts `ui-board` in its place.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Task;
use kangentic_ui_helpers_board::dnd_accessibility::DRAG_START_DISTANCE_PX;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragId, DragItemOptions, DragOverlay, MoveStyle, SortableList, provide_drag_help,
    use_drag_item,
};
use kangentic_ui_kit::{Icon, IconData, icon, use_core};

use super::drag::{self, BoardDrag};
use super::help::Help;
use super::store::Lane;
use super::{BOARD, OPEN, Opened};

const TINT: &str = "color-mix(in srgb, currentcolor 14%, transparent 86%)";
const TINT_EDGE: &str = "color-mix(in srgb, currentcolor 35%, transparent 65%)";

/// The icons of the default columns. `ui-board` has the whole catalog.
fn icon_of(lane: &Lane) -> IconData {
    match lane.icon.as_deref() {
        Some("map") => icon::MAP,
        Some("square-terminal") => icon::SQUARE_TERMINAL,
        Some("code") => icon::CODE,
        Some("flask-conical") => icon::FLASK_CONICAL,
        Some("merge") => icon::MERGE,
        Some("circle-check-big") => icon::CIRCLE_CHECK_BIG,
        _ => icon::LAYERS,
    }
}

#[component]
pub fn Board() -> Element {
    provide_drag_help(Rc::new(Help));
    let core = use_core();
    let drag = use_hook(|| Rc::new(RefCell::new(BoardDrag::default())));
    use_effect({
        let drag = drag.clone();
        move || {
            let _ = BOARD.read();
            BoardDrag::settle(&drag);
        }
    });
    let lanes = use_memo(|| BOARD.read().lanes().to_vec());
    let on = |act: fn(&mut BoardDrag, &kangentic_ui_kit::drag::DragEvent)| {
        let drag = drag.clone();
        move |event| act(&mut drag.borrow_mut(), &event)
    };
    let for_motion = drag.clone();
    let for_end = drag.clone();
    rsx! {
        div { class: "relative flex-1 min-h-0 overflow-x-auto overflow-y-hidden flex flex-col",
            div { class: "flex-1 overflow-x-auto overflow-y-hidden py-4 pl-4",
                DragArea {
                    press_distance: DRAG_START_DISTANCE_PX,
                    collision: drag::collision,
                    drop_motion: move |_| for_motion.borrow().motion(),
                    on_start: on(BoardDrag::start),
                    on_move: on(BoardDrag::moved),
                    on_over: on(BoardDrag::over),
                    on_end: move |event| BoardDrag::end(&for_end, &event, &core),
                    on_cancel: on(|drag, _| drag.cancel()),
                    div {
                        class: "flex gap-4 h-full after:content-[''] after:flex-shrink-0 after:w-px",
                        "data-board-lanes": "true",
                        for lane in lanes() {
                            Column { key: "{lane.id}", lane }
                        }
                    }
                    DragOverlay { content: overlay, pointer_events: "none", will_change: "transform" }
                }
            }
        }
    }
}

fn overlay(id: DragId) -> Element {
    let board = BOARD.read();
    let card = board.lanes().iter().find_map(|lane| {
        let mut cards = lane.cards.iter().chain(&lane.finished);
        cards.find(|card| *card.id == *id).cloned()
    });
    rsx! {
        if let Some(task) = card {
            div { class: "drag-overlay",
                div { class: "drag-overlay-tilt",
                    TaskCard { task, held: true }
                }
            }
        }
    }
}

/// Its place is a target of the drag. Columns do not move here yet.
#[component]
fn Column(lane: Lane) -> Element {
    let item = use_drag_item(DragItemOptions::target(format!("column:{}", lane.id)));
    rsx! {
        div {
            class: "h-full",
            "data-lane-wrapper": "{lane.id}",
            flex: "1 0 288px",
            min_width: "288px",
            max_width: "288px",
            ..item.node(),
            if lane.is_done {
                Done { lane: lane.clone() }
            } else {
                Swimlane { lane: lane.clone() }
            }
        }
    }
}

fn ids(cards: &[Rc<Task>]) -> Vec<DragId> {
    cards.iter().map(|card| card.id.as_str().into()).collect()
}

#[component]
fn Swimlane(lane: Lane) -> Element {
    let list = use_drag_item(DragItemOptions::target(lane.id.clone()));
    let look = if lane.is_first {
        "ring-1 ring-edge/50 bg-surface-raised/70"
    } else {
        "bg-surface-raised/50"
    };
    let tone = if lane.is_first {
        "text-fg"
    } else {
        "text-fg-secondary"
    };
    let column = lane.id.clone();
    rsx! {
        div {
            class: "w-full h-full flex flex-col rounded-lg overflow-clip {look}",
            "data-testid": "swimlane",
            "data-swimlane-id": "{lane.id}",
            "data-swimlane-name": "{lane.name}",
            style: "--drop-color: {lane.color};",
            div { class: "h-0.5 rounded-t-lg", background_color: "{lane.color}" }
            div { class: "px-3 py-2 flex items-center gap-2 border-b border-edge/50 w-full text-left select-none",
                span { color: "{lane.color}",
                    Icon { icon: icon_of(&lane), size: 16.0, stroke_width: 1.75 }
                }
                div { class: "flex items-center gap-2 flex-1 min-w-0",
                    span { class: "text-sm font-medium truncate min-w-0 {tone}", {lane.name.clone()} }
                    span { class: "contents",
                        Count { count: lane.cards.len() }
                    }
                }
            }
            div {
                class: "relative flex-1 overflow-y-auto p-2 space-y-2 min-h-[100px] transition-colors",
                "data-swimlane-task-list": "{lane.id}",
                ..list.node(),
                div { class: "drop-slot", "data-drop-slot": "true", "aria-hidden": "true" }
                SortableList { items: ids(&lane.cards), direction: Direction::Vertical,
                    for task in lane.cards {
                        TaskCard { key: "{task.id}", task }
                    }
                }
            }
            if lane.is_first {
                button {
                    r#type: "button",
                    class: "flex items-center gap-1.5 px-3 py-2.5 border-t border-dashed border-edge/40 text-sm text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover/30 transition-colors w-full text-left cursor-pointer",
                    "data-testid": "add-task",
                    onclick: move |_| *OPEN.write() = Some(Opened::New { column: column.clone() }),
                    Icon { icon: icon::CLIPBOARD_PLUS, size: 16.0 }
                    {t!("Add task")}
                }
            }
        }
    }
}

#[component]
fn Done(lane: Lane) -> Element {
    let zone = use_drag_item(DragItemOptions::target(lane.id.clone()));
    let over = zone.is_over();
    let look = if over {
        "drop-zone-active"
    } else {
        "border-2 border-dashed border-edge/50 text-fg-disabled"
    };
    rsx! {
        div {
            class: "w-full h-full flex flex-col rounded-lg overflow-clip bg-surface-raised/70 ring-1 ring-edge/50",
            "data-testid": "swimlane",
            "data-swimlane-name": "{lane.name}",
            div { class: "h-0.5 rounded-t-lg", background_color: "{lane.color}" }
            div { class: "px-3 py-2 flex items-center gap-2 border-b border-edge/50 w-full text-left select-none",
                span { color: "{lane.color}",
                    Icon { icon: icon_of(&lane), size: 14.0, stroke_width: 1.75 }
                }
                div { class: "flex items-center gap-2 flex-1 min-w-0",
                    span { class: "text-sm font-medium truncate text-fg", {lane.name.clone()} }
                    Count { count: lane.cards.len() }
                }
            }
            div { class: "p-2 flex-shrink-0",
                div {
                    class: "rounded-lg p-4 text-center min-h-[180px] flex items-center justify-center {look}",
                    "data-done-drop-zone": "true",
                    color: if over { lane.color.clone() },
                    ..zone.node(),
                    div { class: "relative z-10 w-full",
                        // A task can be in Done and not be finished. The count above is of these.
                        SortableList { items: ids(&lane.cards), direction: Direction::Vertical,
                            if lane.cards.is_empty() {
                                div { class: "flex flex-col items-center gap-1.5",
                                    Icon { icon: icon::ARROW_DOWN_TO_LINE, size: 20.0, class: "opacity-50" }
                                    span { class: "text-xs", {t!("Drop here to complete")} }
                                }
                            } else {
                                div { class: "space-y-2 w-full",
                                    for task in lane.cards {
                                        TaskCard { key: "{task.id}", task }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "flex-1 min-h-0 flex flex-col gap-1 px-2 py-2 border-t border-edge/50",
                div { class: "py-2 px-2.5 flex-shrink-0 flex items-center rounded-md w-full text-left border border-edge/30 bg-surface-hover/20",
                    span { class: "flex items-center gap-1.5 text-sm font-medium text-fg-muted",
                        Icon { icon: icon::CLIPBOARD_LIST, size: 14.0 }
                        {t!("Completed ({archivedTotalCount})", archivedTotalCount = lane.finished.len())}
                    }
                }
                div { class: "flex-1 min-h-0 overflow-y-auto space-y-1", "data-testid": "finished-tasks",
                    for task in lane.finished {
                        div { key: "{task.id}",
                            TaskCard { task, compact: true }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Count(count: usize) -> Element {
    rsx! {
        span {
            class: "inline-flex items-center justify-center rounded-full leading-none select-none h-[18px] min-w-[18px] px-1 text-[11px] font-semibold proportional-nums border shrink-0 text-fg-muted",
            background_color: TINT,
            border_color: TINT_EDGE,
            span { class: "[text-box:trim-both_cap_alphabetic]", "{count}" }
        }
    }
}

/// A card, or with `held` the copy of it under the pointer.
#[component]
fn TaskCard(task: Rc<Task>, #[props(default)] compact: bool, #[props(default)] held: bool) -> Element {
    let mut options = DragItemOptions::sortable(task.id.as_str());
    options.kind = Some("task");
    options.move_style = MoveStyle::RestsTransformed;
    let item = use_drag_item(options);
    let look = if compact {
        "bg-surface-raised/60 border border-edge/50 rounded-md px-2.5 py-1.5 cursor-grab active:cursor-grabbing select-none hover:border-edge-input transition-colors "
    } else {
        "border rounded-md p-2.5 bg-surface-raised border-edge hover:border-edge-input cursor-grab active:cursor-grabbing select-none transition-colors "
    };
    let title = if compact {
        rsx! {
            span { class: "text-sm text-fg-tertiary truncate flex-1 min-w-0", {task.title.clone()} }
        }
    } else {
        rsx! {
            div { class: "text-sm text-fg font-medium truncate flex-1 min-w-0", {task.title.clone()} }
        }
    };
    let id = task.id.clone();
    rsx! {
        div {
            class: if held { "{look} shadow-xl" } else { "{look}" },
            "data-task-id": "{task.id}",
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            contain: "layout style paint",
            onclick: move |_| *OPEN.write() = Some(Opened::Task(id.clone())),
            ..item.whole(),
            div { class: "flex items-center gap-1.5",
                {title}
                // Two texts, as `#{number}` is in the original. One would be 0.02 pixels narrower.
                span { class: "shrink-0 font-mono text-xs text-fg-muted",
                    "#"
                    "{task.display_id}"
                }
            }
            if !task.description.is_empty() {
                if compact {
                    div { class: "mt-0.5",
                        span { class: "text-xs text-fg-disabled truncate block", {task.description.clone()} }
                    }
                } else {
                    div { class: "text-xs text-fg-faint mt-1.5 line-clamp-3", {task.description.clone()} }
                }
            }
        }
    }
}
