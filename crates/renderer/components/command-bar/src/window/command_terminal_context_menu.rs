//! A menu where the pointer is.

use dioxus::prelude::*;
use kangentic_ui_common::overlays::context_menu_placement::{
    MenuPlacement, MenuSize, Pointer, place_context_menu,
};
use kangentic_ui_common::overlays::portal::Portal;
use kangentic_ui_common::page::{self, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

/// Where a menu of this size goes for a pointer.
fn placed(menu: WebElement, position: Pointer) -> Option<MenuPlacement> {
    let menu = menu.dyn_into::<HtmlElement>().ok()?;
    let border_height = menu.offset_height() - menu.client_height();
    let (width, height) = page::window_size();
    Some(place_context_menu(
        position,
        MenuSize {
            width: f64::from(menu.offset_width()),
            height: f64::from(menu.scroll_height() + border_height),
        },
        MenuSize { width, height },
    ))
}

#[component]
pub fn CommandTerminalContextMenu(
    position: Pointer,
    onclose: EventHandler<()>,
    test_id: &'static str,
    children: Element,
) -> Element {
    let menu = use_element_ref();
    use_outside_press(true, [&menu], move || onclose.call(()));
    use_escape(true, move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        onclose.call(());
    });
    let mut placement = use_signal(|| MenuPlacement {
        left: position.x,
        top: position.y,
        max_height: None,
    });
    use_effect_on(position, {
        let menu = menu.clone();
        move |position| {
            if let Some(place) = menu.get().and_then(|menu| placed(menu, *position)) {
                placement.set(place);
            }
        }
    });
    let MenuPlacement {
        left,
        top,
        max_height,
    } = placement();
    let max_height = max_height.map(|height| format!("{height}px"));
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| {
                let menu = menu.clone();
                rsx! {
                    div {
                        onmounted: move |event| menu.keep(&event),
                        role: "menu",
                        class: "fixed min-w-[170px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-[2147483646] py-1 overlay-popover-in",
                        left: "{left}px",
                        top: "{top}px",
                        overflow_y: if max_height.is_some() { "auto" },
                        max_height: max_height.clone(),
                        transform_origin: "top left",
                        oncontextmenu: move |event| event.prevent_default(),
                        "data-testid": test_id,
                        ..portal,
                        {children.clone()}
                    }
                }
            },
        }
    }
}
