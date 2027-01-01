//! The menu of a row in the backlog, for a right-click or from the row's button.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::overlays::portal::Portal;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{PENCIL, TRASH_2};
use kangentic_ui_stores_board::Rows;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use crate::view::promote_popover::move_targets;

/// Between the menu and the edges of the window.
const EDGE_GAP_PX: f64 = 8.0;
/// Between a button and the menu it opens.
pub const MENU_TRIGGER_GAP_PX: f64 = 4.0;
/// Room for the menu's width at the right of the window.
const MENU_ROOM_PX: f64 = 200.0;

const MENU_ITEM_DEFAULT_CLASS: &str = "w-full px-3 py-1.5 text-sm text-left outline-none flex items-center gap-2 text-fg-secondary hover:bg-surface-hover/40 focus-visible:bg-surface-hover/40";
const MENU_ITEM_DANGER_CLASS: &str = "w-full px-3 py-1.5 text-sm text-left outline-none flex items-center gap-2 text-red-400 hover:bg-red-400/10 focus-visible:bg-red-400/10";

const ITEMS: &str = "[role=\"menuitem\"]";

/// Which edge of the menu is at its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuAlign {
    /// The left one, for a right-click.
    #[default]
    Start,
    /// The right one, for a menu under a button.
    End,
}

/// The button while it is in the page. Its row can have scrolled out of the table.
fn connected(trigger: Option<&WebElement>) -> Option<&WebElement> {
    trigger.filter(|trigger| trigger.is_connected())
}

/// The top of a menu that opens at `y`: over its button when it does not fit below, and never out of the window.
fn top_of(menu: &WebElement, y: f64, trigger: Option<&WebElement>) -> f64 {
    let height = menu
        .dyn_ref::<HtmlElement>()
        .map_or(0.0, |menu| f64::from(menu.offset_height()));
    let bottom_limit = page::window_size().1 - EDGE_GAP_PX;
    if let Some(trigger) = connected(trigger).filter(|_| y + height > bottom_limit) {
        let above = trigger.get_bounding_client_rect().top() - MENU_TRIGGER_GAP_PX - height;
        if above >= EDGE_GAP_PX {
            return above;
        }
    }
    y.min(bottom_limit - height).max(EDGE_GAP_PX)
}

/// The item a key goes to, from the one that has the keyboard.
fn next_item(key: &Key, current: Option<usize>, count: usize) -> Option<usize> {
    match key {
        Key::ArrowDown => Some(current.map_or(0, |current| (current + 1) % count)),
        Key::ArrowUp => Some(current.filter(|current| *current > 0).unwrap_or(count) - 1),
        Key::Home => Some(0),
        Key::End => Some(count - 1),
        _ => None,
    }
}

/// Edit, then the columns to move to, then Delete, as in the menu of a task on the board.
#[component]
pub fn BacklogContextMenu(
    /// Where it opens, from the corner of the window.
    position: (f64, f64),
    #[props(default)] align: MenuAlign,
    /// The button that opened it. A press on it is not outside, the first item gets the keyboard, and the button
    /// has it back when the menu closes.
    trigger: Option<WebElement>,
    swimlanes: Rows<Swimlane>,
    selected_count: usize,
    onmovetoboard: EventHandler<String>,
    onedit: EventHandler<()>,
    ondelete: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let menu = use_element_ref();
    let (x, y) = position;
    let mut top = use_signal(|| y);
    let targets = move_targets(&swimlanes);

    let button = trigger.clone();
    let close_to_trigger = use_callback(move |()| {
        onclose.call(());
        if let Some(button) = connected(button.as_ref()) {
            page::focus(button);
        }
    });
    page::use_document_capture(true, "mousedown", {
        let (menu, trigger) = (menu.clone(), trigger.clone());
        move |event| {
            let target = page::target_node(&event);
            let on_button = connected(trigger.as_ref())
                .is_some_and(|trigger| trigger.contains(target.as_ref()));
            if !on_button && !menu.contains(target.as_ref()) {
                onclose.call(());
            }
        }
    });
    // It goes on to whoever else listens, as in the original.
    page::use_escape(true, move |_| close_to_trigger.call(()));

    use_effect_on((y, trigger.clone(), targets.len(), selected_count), {
        let menu = menu.clone();
        move |(y, trigger, ..)| {
            if let Some(menu) = menu.get() {
                top.set(top_of(&menu, *y, trigger.as_ref()));
            }
        }
    });
    use_effect_on(trigger, {
        let menu = menu.clone();
        move |trigger| {
            let menu = menu.get().filter(|_| trigger.is_some());
            if let Some(first) = menu.and_then(|menu| page::all_in(&menu, ITEMS).into_iter().next())
            {
                page::focus(&first);
            }
        }
    });

    let press_key = {
        let menu: ElementRef = menu.clone();
        move |event: KeyboardEvent| {
            // The key itself goes on from the button.
            if event.key() == Key::Tab {
                close_to_trigger.call(());
                return;
            }
            let items = menu.get().map(|menu| page::all_in(&menu, ITEMS));
            let Some(items) = items.filter(|items| !items.is_empty()) else {
                return;
            };
            let focused = page::focused();
            let current = items.iter().position(|item| Some(item) == focused.as_ref());
            if let Some(next) = next_item(&event.key(), current, items.len()) {
                event.prevent_default();
                page::focus(&items[next]);
            }
        }
    };

    let width = page::window_size().0;
    let (left, right, origin) = match align {
        MenuAlign::End => (None, Some((width - x).max(EDGE_GAP_PX)), "top right"),
        MenuAlign::Start => (Some(x.min(width - MENU_ROOM_PX)), None, "top left"),
    };
    let left = left.map(|left| format!("{left}px"));
    let right = right.map(|right| format!("{right}px"));
    let draw = move |portal: Vec<Attribute>| {
        let menu = menu.clone();
        rsx! {
            div {
                onmounted: {
                    let menu = menu.clone();
                    move |event| menu.keep(&event)
                },
                "data-dismissable-layer": "true",
                role: "menu",
                onkeydown: press_key.clone(),
                class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[180px] max-h-[calc(100vh-16px)] overflow-y-auto overlay-popover-in",
                left: left.clone(),
                right: right.clone(),
                top: "{top}px",
                transform_origin: origin,
                "data-testid": "backlog-row-menu",
                ..portal,
                button {
                    r#type: "button",
                    role: "menuitem",
                    onclick: move |_| {
                        onedit.call(());
                        onclose.call(());
                    },
                    class: MENU_ITEM_DEFAULT_CLASS,
                    "data-testid": "context-edit-item",
                    Icon { icon: PENCIL, size: 14.0, class: "text-fg-faint" }
                    {t!("Edit", context: "button")}
                }
                if !targets.is_empty() {
                    div { class: "border-t border-edge my-1" }
                    div { class: "px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
                        if selected_count > 1 {
                            {t!("Move {selectedCount, plural, one {# item} other {# items}} to", selectedCount = selected_count)}
                        } else {
                            {t!("Move to", context: "menu header")}
                        }
                    }
                    for lane in targets.clone() {
                        button {
                            key: "{lane.id}",
                            r#type: "button",
                            role: "menuitem",
                            onclick: {
                                let id = lane.id.clone();
                                move |_| {
                                    onmovetoboard.call(id.clone());
                                    close_to_trigger.call(());
                                }
                            },
                            class: MENU_ITEM_DEFAULT_CLASS,
                            "data-testid": "context-move-to-board",
                            div {
                                class: "w-2 h-2 rounded-full flex-shrink-0",
                                background_color: lane.color.clone(),
                            }
                            {lane.name.clone()}
                        }
                    }
                }
                div { class: "border-t border-edge my-1" }
                button {
                    r#type: "button",
                    role: "menuitem",
                    onclick: move |_| {
                        ondelete.call(());
                        onclose.call(());
                    },
                    class: MENU_ITEM_DANGER_CLASS,
                    "data-testid": "context-delete-item",
                    Icon { icon: TRASH_2, size: 14.0 }
                    if selected_count > 1 {
                        {t!("Delete {selectedCount, plural, one {# item} other {# items}}", selectedCount = selected_count)}
                    } else {
                        {t!("Delete", context: "button")}
                    }
                }
            }
        }
    };
    rsx! {
        Portal { draw }
    }
}
