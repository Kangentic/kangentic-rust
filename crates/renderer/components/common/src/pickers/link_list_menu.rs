use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use wasm_bindgen::JsCast;

use crate::Tooltip;
use crate::list_keys::unique_keys;
use crate::outside::LinkOpener;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{PopoverOptions, use_popover_position};
use crate::page::{self, ElementRef, Frame, WebEvent, use_element_ref};

/// A row of a list of links: an icon, then a text that is cut short.
pub const LINK_ROW_LAYOUT_CLASS: &str = "grid w-full grid-cols-[14px_minmax(0,1fr)] items-center gap-2 px-3 py-1.5 text-left text-xs text-fg-tertiary transition-colors hover:bg-surface-hover hover:text-fg";

const ROW_CLASS: &str = "grid w-full grid-cols-[14px_minmax(0,1fr)] items-center gap-2 px-3 py-1.5 text-left text-xs text-fg-tertiary transition-colors hover:bg-surface-hover hover:text-fg focus:outline-none focus-visible:bg-surface-hover focus-visible:text-fg focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent";

#[derive(Clone, PartialEq)]
pub struct LinkListItem {
    pub url: String,
    pub tip_label: Option<String>,
    /// What it does in place of opening its link.
    pub onselect: Option<Callback<()>>,
    /// Two elements: an icon and a text.
    pub content: Element,
    /// `data-` attributes of the row.
    pub data_attributes: Vec<(&'static str, String)>,
}

/// The last row, under a line.
#[derive(Clone, PartialEq)]
pub struct LinkListEditItem {
    pub icon: Element,
    pub label: Element,
    pub onselect: Callback<()>,
}

/// The place a key moves the focus to, or `None` for a key that is not the menu's.
fn row_for_key(key: &Key, current: Option<usize>, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        Key::Home => Some(0),
        Key::End => Some(last),
        Key::ArrowDown => Some(
            current
                .filter(|current| *current < last)
                .map_or(0, |current| current + 1),
        ),
        Key::ArrowUp => Some(
            current
                .filter(|current| *current > 0)
                .map_or(last, |current| current - 1),
        ),
        _ => None,
    }
}

fn focus_anchor(anchor: &ElementRef) {
    let Some(anchor) = anchor.get() else {
        return;
    };
    let is_button = anchor.matches("button").unwrap_or_default();
    let button = if is_button {
        Some(anchor)
    } else {
        anchor.query_selector("button").ok().flatten()
    };
    if let Some(button) = button {
        page::focus(&button);
    }
}

/// Whether a click came from the keyboard.
fn is_key_click(event: &MouseEvent) -> bool {
    let event = event
        .web()
        .and_then(|event| event.dyn_into::<web_sys::UiEvent>().ok());
    event.is_some_and(|event| event.detail() == 0)
}

/// The links behind one pill or button.
#[component]
pub fn LinkListMenu(
    open: bool,
    onclose: EventHandler<()>,
    anchor: ElementRef,
    items: Vec<LinkListItem>,
    opener: Option<LinkOpener>,
    edit_item: Option<LinkListEditItem>,
    #[props(default)] wide: bool,
    #[props(into)] test_id: String,
) -> Element {
    let menu = use_element_ref();
    let placement = use_popover_position(&anchor, &menu, open, PopoverOptions::FIXED);
    page::use_outside_press(open, [&anchor, &menu], move || onclose.call(()));
    page::use_escape(open, {
        let anchor = anchor.clone();
        move |event| {
            event.prevent_default();
            event.stop_immediate_propagation();
            onclose.call(());
            focus_anchor(&anchor);
        }
    });
    let first_focus = use_hook(|| Rc::new(RefCell::new(None::<Frame>)));
    use_effect({
        let menu = menu.clone();
        use_reactive!(|open| {
            let menu = menu.clone();
            let focus = move || {
                let rows = menu
                    .get()
                    .map(|menu| page::all_in(&menu, "[role=\"menuitem\"]"));
                if let Some(first) = rows.as_deref().and_then(<[_]>::first) {
                    page::focus(first);
                }
            };
            *first_focus.borrow_mut() = open.then(|| Frame::new(focus)).flatten();
        })
    });
    let keydown = {
        let menu = menu.clone();
        move |event: KeyboardEvent| {
            let rows = menu
                .get()
                .map(|menu| page::all_in(&menu, "[role=\"menuitem\"]"))
                .unwrap_or_default();
            let focused = page::focused();
            let current = rows.iter().position(|row| Some(row) == focused.as_ref());
            if let Some(next) = row_for_key(&event.key(), current, rows.len()) {
                event.prevent_default();
                page::focus(&rows[next]);
            }
            page::stop(&event);
        }
    };
    let class = if wide {
        "fixed z-[2147483646] flex w-max min-w-[300px] max-w-[min(400px,calc(100vw-16px))] flex-col rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl"
    } else {
        "fixed z-[2147483646] flex w-[300px] max-w-[calc(100vw-16px)] flex-col rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl"
    };
    let edit_test_id = format!("{test_id}-edit");
    let keys = unique_keys(items.iter().map(|item| item.url.as_str()));
    rsx! {
        OverlayPopover {
            open,
            popover: menu,
            portal: true,
            role: "menu",
            transform_origin: placement.center_origin(),
            class,
            "data-testid": test_id.clone(),
            // What is under the menu in the component tree, such as a card, hears nothing of it.
            div {
                class: "flex min-h-0 flex-col",
                onclick: move |event| page::stop(&event),
                onmousedown: move |event| page::stop(&event),
                onpointerdown: move |event| page::stop(&event),
                ondoubleclick: move |event| page::stop(&event),
                oncontextmenu: move |event| page::stop_context_menu(&event),
                onkeydown: keydown,
                div { class: "flex max-h-[min(256px,var(--popover-available-height,256px))] flex-col overflow-y-auto",
                    for (key, item) in keys.into_iter().zip(items) {
                        LinkRow { key: "{key}", item, opener: opener.clone(), onclose, anchor: anchor.clone(), test_id: "{test_id}-row" }
                    }
                }
                if let Some(edit) = edit_item {
                    div { class: "mx-2 my-1 border-t border-edge-input/50" }
                    button {
                        r#type: "button",
                        role: "menuitem",
                        class: ROW_CLASS,
                        onclick: move |_| {
                            onclose.call(());
                            edit.onselect.call(());
                        },
                        "data-testid": edit_test_id,
                        span { class: "flex text-fg-muted", {edit.icon} }
                        span { {edit.label} }
                    }
                }
            }
        }
    }
}

#[component]
fn LinkRow(
    item: LinkListItem,
    opener: Option<LinkOpener>,
    onclose: EventHandler<()>,
    anchor: ElementRef,
    test_id: String,
) -> Element {
    let is_link = item.onselect.is_none();
    let rows = opener
        .as_ref()
        .filter(|_| is_link)
        .map(|opener| opener.rows.clone());
    let data = item.data_attributes.iter();
    let mut data: Vec<Attribute> = data
        .map(|(name, value)| Attribute::new(name, value.clone(), None, false))
        .collect();
    data.sort_by_key(|attribute| attribute.name);
    rsx! {
        Tooltip {
            label: item.tip_label.clone().unwrap_or_default(),
            destination: is_link.then(|| item.url.clone()),
            rows: rows.unwrap_or_default(),
            describe: false,
            draw: move |tip: Vec<Attribute>| {
                let (url, onselect, anchor) = (item.url.clone(), item.onselect, anchor.clone());
                let open = opener.as_ref().map(|opener| opener.open);
                rsx! {
                    button {
                        r#type: "button",
                        role: "menuitem",
                        class: ROW_CLASS,
                        onclick: move |event| {
                            if let Some(onselect) = onselect {
                                onselect.call(());
                            } else if let Some(open) = open {
                                open.call((url.clone(), page::click_modifiers(&event)));
                            }
                            onclose.call(());
                            if is_key_click(&event) {
                                focus_anchor(&anchor);
                            }
                        },
                        "data-testid": test_id.clone(),
                        ..data.clone(),
                        ..tip,
                        {item.content.clone()}
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrows_go_round() {
        assert_eq!(row_for_key(&Key::ArrowDown, None, 3), Some(0));
        assert_eq!(row_for_key(&Key::ArrowDown, Some(1), 3), Some(2));
        assert_eq!(row_for_key(&Key::ArrowDown, Some(2), 3), Some(0));
        assert_eq!(row_for_key(&Key::ArrowUp, None, 3), Some(2));
        assert_eq!(row_for_key(&Key::ArrowUp, Some(0), 3), Some(2));
        assert_eq!(row_for_key(&Key::ArrowUp, Some(2), 3), Some(1));
        assert_eq!(row_for_key(&Key::Home, Some(2), 3), Some(0));
        assert_eq!(row_for_key(&Key::End, Some(0), 3), Some(2));
        assert_eq!(row_for_key(&Key::Enter, Some(0), 3), None);
        assert_eq!(row_for_key(&Key::ArrowDown, None, 0), None);
    }
}
