//! The board of the original's web demo with 100 cards, to compare the look and to measure a drag.
//!
//! It is not the port of the board. `scripts/port-trials/board-record.js` wrote `board.json`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragHelp, DragId, DragItemOptions, DragNews, DragOverlay, MoveStyle, Over,
    SortableList, provide_drag_help, use_drag_item,
};
use kangentic_ui_kit::{Icon, IconData, icon};
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DRAG_START_DISTANCE_PX, DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions,
    drag_moved_text, drag_started_text, sortable_role_description,
};
use serde::{Deserialize, Deserializer};

use super::board_drag::{self, BoardDrag};

const TINT: &str = "color-mix(in srgb, currentcolor 14%, transparent 86%)";
const TINT_EDGE: &str = "color-mix(in srgb, currentcolor 35%, transparent 65%)";

/// Kept through a patch, as every state of the app has to be.
pub static LANES: GlobalSignal<Vec<Lane>> = Signal::global(recorded);

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Lane {
    pub id: String,
    pub name: String,
    pub color: String,
    /// The heading over Done's finished cards.
    completed: Option<String>,
    #[serde(deserialize_with = "shared")]
    pub cards: Vec<Rc<Card>>,
    #[serde(skip)]
    finished: Vec<Rc<Card>>,
}

impl Lane {
    pub fn is_done(&self) -> bool {
        self.completed.is_some()
    }

    fn icon(&self) -> IconData {
        match self.name.as_str() {
            "Planning" => icon::MAP,
            "Executing" => icon::SQUARE_TERMINAL,
            "Code Review" => icon::CODE,
            "Testing" => icon::FLASK_CONICAL,
            "Merge" => icon::MERGE,
            "Done" => icon::CIRCLE_CHECK_BIG,
            _ => icon::LAYERS,
        }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
pub struct Card {
    pub id: String,
    class: String,
    title: String,
    number: String,
    mark: Option<Markup>,
    priority: Option<Priority>,
    parts: Vec<Part>,
}

/// What other tasks port, as the original drew it.
#[derive(Debug, PartialEq, Deserialize)]
struct Markup {
    class: String,
    html: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Priority {
    label: String,
    filled: usize,
    color: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum Part {
    Text { text: String, class: String },
    Pills { pills: Vec<Label> },
    Markup { markup: Markup },
}

#[derive(Debug, PartialEq, Deserialize)]
struct Label {
    text: String,
    color: String,
}

fn shared<'de, D: Deserializer<'de>>(cards: D) -> Result<Vec<Rc<Card>>, D::Error> {
    let cards = Vec::<Card>::deserialize(cards)?;
    Ok(cards.into_iter().map(Rc::new).collect())
}

fn recorded() -> Vec<Lane> {
    let mut lanes: Vec<Lane> = serde_json::from_str(include_str!("board.json")).unwrap_or_default();
    for lane in lanes.iter_mut().filter(|lane| lane.is_done()) {
        lane.finished = std::mem::take(&mut lane.cards);
    }
    lanes
}

/// The app's texts. `ui-app` adds the keyboard rule, which is `reached_by_keyboard` here.
struct Help;

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, _: &web_sys::Element) -> bool {
        true
    }
}

/// `?page=board`, with `&theme=light` for the light look. It sits where the original's board sits in a
/// 1600 by 1000 window.
#[component]
pub fn Board() -> Element {
    provide_drag_help(Rc::new(Help));
    use_hook(board_drag::set_theme);
    let drag = use_hook(|| Rc::new(RefCell::new(BoardDrag::default())));
    use_effect({
        let drag = drag.clone();
        move || {
            let _ = LANES.read();
            BoardDrag::settle(&drag);
        }
    });
    let lanes = LANES.read();
    let columns: Vec<DragId> = lanes.iter().map(|lane| column_id(&lane.id)).collect();
    let on = |act: fn(&mut BoardDrag, &kangentic_ui_kit::drag::DragEvent)| {
        let drag = drag.clone();
        move |event| act(&mut drag.borrow_mut(), &event)
    };
    let for_motion = drag.clone();
    let for_end = drag.clone();
    rsx! {
        div { class: "fixed bg-surface text-fg", left: "344px", top: "91px", right: "0", height: "589px",
            div { class: "relative h-full overflow-x-auto overflow-y-hidden flex flex-col",
                div { class: "flex-1 overflow-x-auto overflow-y-hidden py-4 pl-4",
                    DragArea {
                        press_distance: DRAG_START_DISTANCE_PX,
                        collision: board_drag::collision,
                        drop_motion: move |_| for_motion.borrow().motion(),
                        on_start: on(BoardDrag::start),
                        on_move: on(BoardDrag::moved),
                        on_over: on(BoardDrag::over),
                        on_end: move |event| BoardDrag::end(&for_end, &event),
                        on_cancel: on(|drag, _| drag.cancel()),
                        SortableList { items: columns, direction: Direction::Horizontal,
                            div {
                                class: "flex gap-4 h-full after:content-[''] after:flex-shrink-0 after:w-px",
                                "data-board-lanes": "true",
                                for lane in lanes.iter() {
                                    Column { key: "{lane.id}", lane: lane.clone() }
                                }
                            }
                        }
                        DragOverlay { content: overlay, pointer_events: "none", will_change: "transform" }
                    }
                }
            }
        }
    }
}

fn overlay(id: DragId) -> Element {
    let lanes = LANES.read();
    let card = lanes.iter().find_map(|lane| {
        let mut cards = lane.cards.iter().chain(&lane.finished);
        cards.find(|card| *card.id == *id).cloned()
    });
    rsx! {
        if let Some(card) = card {
            div { class: "drag-overlay",
                div { class: "drag-overlay-tilt",
                    TaskCard { card, held: true }
                }
            }
        }
    }
}

fn column_id(lane: &str) -> DragId {
    format!("column:{lane}").into()
}

#[component]
fn Column(lane: Lane) -> Element {
    let mut options = DragItemOptions::sortable(column_id(&lane.id));
    options.kind = Some("column");
    options.move_style = MoveStyle::Exact;
    let item = use_drag_item(options);
    let handle = item.handle();
    rsx! {
        div {
            class: "h-full",
            "data-lane-wrapper": "{lane.id}",
            flex: "1 0 288px",
            min_width: "288px",
            max_width: "288px",
            opacity: if item.is_dragging() { "0.5" } else { "1" },
            z_index: if item.is_dragging() { "10" },
            ..item.node(),
            if lane.is_done() {
                Done { lane: lane.clone() }
            } else {
                Swimlane { lane: lane.clone(), handle }
            }
        }
    }
}

#[component]
fn Swimlane(lane: Lane, handle: Vec<Attribute>) -> Element {
    let list = use_drag_item(DragItemOptions::target(lane.id.clone()));
    let is_first = lane.name == "To Do";
    let look = if is_first {
        "ring-1 ring-edge/50 bg-surface-raised/70"
    } else {
        "bg-surface-raised/50"
    };
    let tone = if is_first {
        "text-fg"
    } else {
        "text-fg-secondary"
    };
    let items: Vec<DragId> = lane
        .cards
        .iter()
        .map(|card| card.id.as_str().into())
        .collect();
    rsx! {
        div {
            class: "w-full h-full flex flex-col rounded-lg overflow-clip {look}",
            "data-testid": "swimlane",
            "data-swimlane-id": "{lane.id}",
            style: "--drop-color: {lane.color};",
            div { class: "h-0.5 rounded-t-lg", background_color: "{lane.color}" }
            div { class: "px-3 py-2 flex items-center gap-2 border-b border-edge/50 w-full text-left hover:bg-surface-hover/30 transition-colors cursor-pointer select-none",
                if !is_first {
                    div {
                        class: "text-fg-disabled hover:text-fg-muted cursor-grab active:cursor-grabbing transition-colors -ml-1",
                        "aria-label": "Reorder {lane.name} column",
                        ..handle,
                        Icon { icon: icon::GRIP_VERTICAL, size: 14.0 }
                    }
                }
                span { color: "{lane.color}",
                    Icon { icon: lane.icon(), size: 16.0, stroke_width: 1.75 }
                }
                div { class: "flex items-center gap-2 flex-1 min-w-0",
                    span { class: "text-sm font-medium truncate min-w-0 {tone}", {lane.name.clone()} }
                    span { class: "contents",
                        Count { count: lane.cards.len(), class: "shrink-0 text-fg-muted" }
                    }
                }
                Menu {}
            }
            div {
                class: "relative flex-1 overflow-y-auto p-2 space-y-2 min-h-[100px] transition-colors",
                "data-swimlane-task-list": "{lane.id}",
                ..list.node(),
                div { class: "drop-slot", "data-drop-slot": "true", "aria-hidden": "true" }
                SortableList { items, direction: Direction::Vertical,
                    for card in lane.cards {
                        TaskCard { key: "{card.id}", card }
                    }
                }
            }
            if is_first {
                button {
                    r#type: "button",
                    class: "flex items-center gap-1.5 px-3 py-2.5 border-t border-dashed border-edge/40 text-sm text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover/30 transition-colors w-full text-left cursor-pointer",
                    Icon { icon: icon::CLIPBOARD_PLUS, size: 16.0 }
                    "Add task"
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
    let items: Vec<DragId> = lane
        .cards
        .iter()
        .map(|card| card.id.as_str().into())
        .collect();
    let total = lane.completed.clone().unwrap_or_default();
    let number: String = total.chars().filter(char::is_ascii_digit).collect();
    rsx! {
        div {
            class: "w-full h-full flex flex-col rounded-lg overflow-clip bg-surface-raised/70 ring-1 ring-edge/50",
            "data-testid": "swimlane",
            div { class: "h-0.5 rounded-t-lg", background_color: "{lane.color}" }
            div { class: "px-3 py-2 flex items-center gap-2 border-b border-edge/50 w-full text-left",
                span { color: "{lane.color}",
                    Icon { icon: lane.icon(), size: 14.0, stroke_width: 1.75 }
                }
                button {
                    r#type: "button",
                    class: "flex items-center gap-2 flex-1 min-w-0 rounded hover:bg-surface-hover/30 transition-colors",
                    span { class: "text-sm font-medium truncate text-fg", {lane.name.clone()} }
                    Count { count: lane.cards.len(), class: "shrink-0 text-fg-muted" }
                }
                Menu {}
            }
            div { class: "p-2 flex-shrink-0",
                div {
                    class: "rounded-lg p-4 text-center min-h-[180px] flex items-center justify-center {look}",
                    "data-done-drop-zone": "true",
                    color: if over { lane.color.clone() },
                    ..zone.node(),
                    div { class: "relative z-10 w-full",
                        SortableList { items, direction: Direction::Vertical,
                            if lane.cards.is_empty() {
                                div { class: "flex flex-col items-center gap-1.5",
                                    Icon { icon: icon::ARROW_DOWN_TO_LINE, size: 20.0, class: "opacity-50" }
                                    span { class: "text-xs", "Drop here to complete" }
                                }
                            } else {
                                div { class: "space-y-2 w-full",
                                    for card in lane.cards {
                                        TaskCard { key: "{card.id}", card }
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
                    class: "py-2 px-2.5 flex-shrink-0 flex items-center justify-between rounded-md transition-colors w-full text-left border border-edge/30 bg-surface-hover/20 hover:bg-surface-hover/40 hover:border-edge/50 cursor-pointer group",
                    span { class: "flex items-center gap-1.5 text-sm font-medium text-fg-muted",
                        Icon { icon: icon::CLIPBOARD_LIST, size: 14.0 }
                        {total}
                    }
                    Icon {
                        icon: icon::MAXIMIZE_2,
                        size: 14.0,
                        class: "text-fg-disabled group-hover:text-fg-muted transition-colors",
                    }
                }
                div { class: "flex-1 min-h-0 overflow-y-auto space-y-1",
                    for card in lane.finished {
                        div { key: "{card.id}",
                            TaskCard { card, compact: true }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "w-full rounded-md px-2.5 py-2 transition-colors flex items-center gap-2 justify-center border border-edge/50 hover:border-edge-input bg-surface-hover/30 hover:bg-surface-hover/60 text-fg-muted hover:text-fg-secondary",
                        Icon { icon: icon::MAXIMIZE_2, size: 14.0 }
                        span { class: "text-sm", "View all" }
                        Count { count: number.parse().unwrap_or(0), class: "" }
                    }
                }
            }
        }
    }
}

#[component]
fn Menu() -> Element {
    rsx! {
        div { class: "flex-shrink-0 flex",
            div { class: "relative flex-shrink-0",
                button {
                    class: "flex-shrink-0 p-0.5 rounded text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover transition-colors",
                    "aria-label": "Column actions",
                    Icon { icon: icon::ELLIPSIS, size: 14.0 }
                }
            }
        }
    }
}

#[component]
fn Count(count: usize, class: &'static str) -> Element {
    rsx! {
        span {
            class: "inline-flex items-center justify-center rounded-full leading-none select-none h-[18px] min-w-[18px] px-1 text-[11px] font-semibold proportional-nums border {class}",
            background_color: TINT,
            border_color: TINT_EDGE,
            span { class: "[text-box:trim-both_cap_alphabetic]", "{count}" }
        }
    }
}

/// A card, or with `held` the copy of it under the pointer.
#[component]
fn TaskCard(
    card: Rc<Card>,
    #[props(default)] compact: bool,
    #[props(default)] held: bool,
) -> Element {
    let mut options = DragItemOptions::sortable(card.id.as_str());
    options.kind = Some("task");
    options.move_style = MoveStyle::RestsTransformed;
    let item = use_drag_item(options);
    let title = if compact {
        rsx! {
            span { class: "text-sm text-fg-tertiary truncate flex-1 min-w-0", {card.title.clone()} }
        }
    } else {
        rsx! {
            div { class: "text-sm text-fg font-medium truncate flex-1 min-w-0", {card.title.clone()} }
        }
    };
    rsx! {
        div {
            class: if held { "{card.class} shadow-xl" } else { "{card.class}" },
            "data-task-id": "{card.id}",
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            contain: "layout style paint",
            ..item.whole(),
            div { class: "flex items-center gap-1.5",
                if let Some(mark) = &card.mark {
                    svg {
                        view_box: "0 0 24 24",
                        width: "16",
                        height: "16",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        class: "{mark.class}",
                        dangerous_inner_html: "{mark.html}",
                    }
                }
                {title}
                // Two texts, as `#{number}` is in the original. One would be 0.02 pixels narrower.
                span { class: "shrink-0 font-mono text-xs text-fg-muted",
                    "#"
                    {card.number.trim_start_matches('#').to_owned()}
                }
                if let Some(priority) = &card.priority {
                    span {
                        class: "inline-flex shrink-0 items-center",
                        role: "img",
                        "aria-label": "{priority.label}",
                        span { class: "inline-flex shrink-0 items-center", height: "10px", gap: "2px",
                            for bar in 0..4 {
                                span {
                                    class: "block",
                                    width: "3px",
                                    height: "10px",
                                    border_radius: "1px",
                                    background_color: "{priority.color}",
                                    opacity: if bar < priority.filled { "1" } else { "0.3" },
                                }
                            }
                        }
                    }
                }
            }
            for part in &card.parts {
                {show_part(part, compact)}
            }
        }
    }
}

fn show_part(part: &Part, compact: bool) -> Element {
    match part {
        Part::Text { text, class } => rsx! {
            div { class: "{class}", {text.clone()} }
        },
        Part::Pills { pills } => rsx! {
            div { class: if compact { "mt-1" } else { "mt-1.5" },
                div { class: "flex flex-wrap gap-1.5",
                    for pill in pills {
                        span {
                            class: "inline-flex items-center justify-center select-none gap-1 min-h-[22px] px-1.5 py-[3px] text-xs rounded-full font-medium border",
                            color: "{pill.color}",
                            background_color: TINT,
                            border_color: TINT_EDGE,
                            span { class: "[text-box:trim-both_cap_alphabetic]", {pill.text.clone()} }
                        }
                    }
                }
            }
        },
        Part::Markup { markup } => rsx! {
            div { class: "{markup.class}", dangerous_inner_html: "{markup.html}" }
        },
    }
}
