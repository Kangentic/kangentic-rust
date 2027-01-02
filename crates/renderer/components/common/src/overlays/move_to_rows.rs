//! The columns a card can move to, as the rows of a menu: those of its own board, and then a row for each other board
//! that opens its columns beside it (`MoveToRows.tsx` of 0.77.0).

use std::collections::HashMap;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_LEFT, CHEVRON_RIGHT, SQUARE_KANBAN};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::{MoveTargets, OtherBoard, Shared};
use wasm_bindgen::JsCast;

use crate::Tooltip;
use crate::marks::swimlane_icons::SwimlaneIcon;
use crate::overlays::menu_flyout::use_leave_with_flyout;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverStrategy, use_popover_position,
};
use crate::page::{self, ElementRef, WebEvent, use_element_ref};

pub const MOVE_HEADER_CLASS: &str =
    "px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveRowLook {
    #[default]
    Menu,
    /// Smaller, for the menu of a task's window.
    Compact,
}

impl MoveRowLook {
    const fn row(self) -> &'static str {
        match self {
            Self::Menu => {
                "w-full px-3 py-1.5 text-sm text-left flex items-center gap-2 text-fg-secondary outline-none"
            }
            Self::Compact => {
                "w-full px-3 py-1.5 text-xs text-left flex items-center gap-2 text-fg-tertiary outline-none transition-colors"
            }
        }
    }

    const fn live(self) -> &'static str {
        match self {
            Self::Menu => "hover:bg-surface-hover/40 focus-visible:bg-surface-hover/40",
            Self::Compact => {
                "hover:bg-surface-hover hover:text-fg focus-visible:bg-surface-hover focus-visible:text-fg"
            }
        }
    }

    const fn open(self) -> &'static str {
        match self {
            Self::Menu => "bg-surface-hover/40",
            Self::Compact => "bg-surface-hover text-fg",
        }
    }
}

/// The menu around these rows closes on a press outside of it. It has to ask
/// [`use_press_outside_menu`](super::menu_flyout::use_press_outside_menu), because the columns of another board are
/// drawn outside of it too.
#[component]
pub fn MoveToRows(
    targets: MoveTargets,
    /// Hears the id of the column.
    onpick: EventHandler<String>,
    /// Why a column takes no task now, by its id.
    #[props(default)]
    refusals: HashMap<String, String>,
    #[props(default)] look: MoveRowLook,
    /// The rows are items of a menu that says so.
    #[props(default)]
    in_menu: bool,
    row_test_id: &'static str,
) -> Element {
    let mut open_board = use_signal(|| None::<String>);
    let role = in_menu.then_some("menuitem");
    let MoveTargets { own, others } = targets;
    rsx! {
        for lane in own.iter().cloned() {
            ColumnRow {
                key: "{lane.id}",
                refusal: refusals.get(&lane.id).cloned(),
                lane,
                look,
                role,
                test_id: row_test_id,
                onpick,
            }
        }
        if !others.is_empty() {
            if !own.is_empty() {
                div { class: "border-t border-edge my-1" }
            }
            div { class: MOVE_HEADER_CLASS, {t!("Move to board")} }
            for board in others {
                BoardRow {
                    key: "{board.board_id}",
                    is_open: open_board().as_ref() == Some(&board.board_id),
                    onopenchange: {
                        let id = board.board_id.clone();
                        move |opens: bool| {
                            if opens {
                                open_board.set(Some(id.clone()));
                            } else if open_board.peek().as_ref() == Some(&id) {
                                open_board.set(None);
                            }
                        }
                    },
                    board,
                    refusals: refusals.clone(),
                    look,
                    role,
                    row_test_id,
                    onpick,
                }
            }
        }
    }
}

#[component]
fn ColumnRow(
    lane: Shared<Swimlane>,
    refusal: Option<String>,
    look: MoveRowLook,
    role: Option<&'static str>,
    test_id: &'static str,
    onpick: EventHandler<String>,
) -> Element {
    let refusal = refusal.unwrap_or_default();
    let is_refused = !refusal.is_empty();
    let state = if is_refused {
        "opacity-40 cursor-not-allowed"
    } else {
        look.live()
    };
    let class = format!("{} {state}", look.row());
    rsx! {
        Tooltip {
            label: refusal,
            draw: move |tip: Vec<Attribute>| {
                let id = lane.id.clone();
                rsx! {
                    button {
                        r#type: "button",
                        role,
                        onclick: move |_| {
                            if !is_refused {
                                onpick.call(id.clone());
                            }
                        },
                        aria_disabled: if is_refused { "true" },
                        class: class.clone(),
                        "data-testid": test_id,
                        "data-swimlane-id": lane.id.clone(),
                        ..tip,
                        span { class: "flex-shrink-0", color: lane.color.clone(),
                            SwimlaneIcon {
                                swimlane: (*lane).clone(),
                                size: 14.0,
                                dot_class: "w-2 h-2 mx-[3px] rounded-full",
                            }
                        }
                        {lane.name.clone()}
                    }
                }
            },
        }
    }
}

/// The row that the arrow keys go to, from the one that has the keyboard. `None` for another key.
fn next_row(key: &Key, current: Option<usize>, count: usize) -> Option<usize> {
    match key {
        Key::ArrowDown => Some(current.map_or(0, |current| (current + 1) % count)),
        Key::ArrowUp => Some(current.filter(|current| *current > 0).unwrap_or(count) - 1),
        Key::Home => Some(0),
        Key::End => Some(count - 1),
        _ => None,
    }
}

fn rows_of(flyout: &ElementRef) -> Vec<web_sys::Element> {
    flyout
        .get()
        .map(|flyout| page::all_in(&flyout, "button"))
        .unwrap_or_default()
}

fn focus_first(flyout: &ElementRef) {
    if let Some(first) = rows_of(flyout).first() {
        page::focus(first);
    }
}

/// A press of Enter or Space. A click of the mouse counts its presses, and the pointer has opened the list before it.
fn is_by_keyboard(event: &MouseEvent) -> bool {
    let event = event.web();
    let event = event.and_then(|event| event.dyn_into::<web_sys::MouseEvent>().ok());
    event.is_some_and(|event| event.detail() == 0)
}

/// Another board, with its columns beside it.
#[component]
fn BoardRow(
    board: OtherBoard,
    is_open: bool,
    onopenchange: EventHandler<bool>,
    refusals: HashMap<String, String>,
    look: MoveRowLook,
    role: Option<&'static str>,
    row_test_id: &'static str,
    onpick: EventHandler<String>,
) -> Element {
    let (area, row, flyout) = (use_element_ref(), use_element_ref(), use_element_ref());
    // Opened by a key, the list takes the keyboard. Under the pointer it does not.
    let mut takes_keyboard = use_hook(|| CopyValue::new(false));
    let options = PopoverOptions {
        mode: PopoverMode::Flyout,
        strategy: PopoverStrategy::Fixed,
        ..PopoverOptions::default()
    };
    let placement = use_popover_position(&row, &flyout, is_open, options);
    let opens_left = placement.horizontal == PopoverHorizontal::Left;
    use_leave_with_flyout(is_open, &area, move || onopenchange.call(false));
    use_effect_on(is_open, {
        let flyout = flyout.clone();
        move |is_open| {
            if *is_open && takes_keyboard() {
                takes_keyboard.set(false);
                focus_first(&flyout);
            }
        }
    });
    let open_by_key = use_callback({
        let flyout = flyout.clone();
        move |is_open: bool| {
            if is_open {
                focus_first(&flyout);
            } else {
                takes_keyboard.set(true);
                onopenchange.call(true);
            }
        }
    });
    let press_key = {
        let (row, flyout) = (row.clone(), flyout.clone());
        move |event: KeyboardEvent| {
            let key = event.key();
            if key == Key::ArrowLeft {
                onopenchange.call(false);
                if let Some(row) = row.get() {
                    page::focus(&row);
                }
            } else {
                let rows = rows_of(&flyout);
                let focused = page::focused();
                let current = rows.iter().position(|row| Some(row) == focused.as_ref());
                let Some(next) = next_row(&key, current, rows.len().max(1)) else {
                    return;
                };
                if let Some(next) = rows.get(next) {
                    page::focus(next);
                }
            }
            // The menu around it moves between its own rows on these keys, and hears this event too.
            event.prevent_default();
            event.stop_propagation();
        }
    };
    let side = if opens_left {
        CHEVRON_LEFT
    } else {
        CHEVRON_RIGHT
    };
    let open_class = if is_open { look.open() } else { "" };
    let class = format!("{} {} {open_class}", look.row(), look.live());
    rsx! {
        div {
            onmounted: move |event| area.keep(&event),
            onmouseenter: move |_| onopenchange.call(true),
            button {
                onmounted: move |event| row.keep(&event),
                r#type: "button",
                role,
                "aria-haspopup": "menu",
                "aria-expanded": "{is_open}",
                onclick: move |event| {
                    if is_by_keyboard(&event) {
                        open_by_key.call(is_open);
                    } else {
                        onopenchange.call(true);
                    }
                },
                onkeydown: move |event| {
                    if event.key() == Key::ArrowRight {
                        event.prevent_default();
                        open_by_key.call(is_open);
                    }
                },
                class,
                "data-testid": "move-to-board",
                Icon { icon: SQUARE_KANBAN, size: 14.0, class: "text-fg-faint flex-shrink-0" }
                span { class: "flex-1", {board.board_name.clone()} }
                Icon { icon: side, size: 14.0, class: "text-fg-faint flex-shrink-0" }
            }
            OverlayPopover {
                open: is_open,
                popover: flyout,
                portal: true,
                role: role.map(|_| "menu"),
                transform_origin: if opens_left { "right top" } else { "left top" },
                class: "fixed z-[2147483646] min-w-[150px] max-h-[calc(100vh-16px)] overflow-y-auto bg-surface-raised border border-edge-input rounded-md shadow-xl py-1",
                "data-testid": "move-to-board-flyout",
                "data-menu-flyout": "",
                div { onkeydown: press_key,
                    for lane in board.lanes {
                        ColumnRow {
                            key: "{lane.id}",
                            refusal: refusals.get(&lane.id).cloned(),
                            lane,
                            look,
                            role,
                            test_id: row_test_id,
                            onpick,
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrows_go_around_the_list() {
        let next = |key: Key, current| next_row(&key, current, 3);
        assert_eq!(next(Key::ArrowDown, None), Some(0));
        assert_eq!(next(Key::ArrowDown, Some(0)), Some(1));
        assert_eq!(next(Key::ArrowDown, Some(2)), Some(0));
        assert_eq!(next(Key::ArrowUp, None), Some(2));
        assert_eq!(next(Key::ArrowUp, Some(0)), Some(2));
        assert_eq!(next(Key::ArrowUp, Some(2)), Some(1));
        assert_eq!(next(Key::Home, Some(2)), Some(0));
        assert_eq!(next(Key::End, None), Some(2));
        assert_eq!(next(Key::Enter, Some(1)), None);
    }
}
