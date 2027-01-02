//! The menu of the left panel, for its groups, its projects, their boards and its empty space. It opens at the pointer.

use dioxus::prelude::*;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::popover_position::{
    PopoverMode, PopoverOptions, use_popover_position,
};
use kangentic_ui_common::page::{
    ElementRef, is_key, stop, target_node, use_document_bubble, use_element_ref, window_size,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_RIGHT, IconData};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

/// How far a menu stays from the window's edge.
const EDGE_GAP_PX: f64 = 8.0;

const ITEM_CLASS: &str = "flex items-center gap-2 w-full px-3 py-1.5 text-sm transition-colors text-left disabled:opacity-40 disabled:cursor-not-allowed";
const ITEM_TONE_CLASS: &str = "text-fg-secondary enabled:hover:bg-surface-hover";
const DANGER_TONE_CLASS: &str = "text-red-400 enabled:hover:bg-red-400/10";

/// A place in the window: `clientX` and `clientY`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuPoint {
    pub x: f64,
    pub y: f64,
}

impl MenuPoint {
    /// Where a mouse event was. The browser's own menu stays away, and nothing around hears the event.
    pub(super) fn take(event: &MouseEvent) -> Self {
        event.prevent_default();
        stop(event);
        Self::of(event)
    }

    pub(super) fn of(event: &MouseEvent) -> Self {
        let place = event.client_coordinates();
        Self {
            x: place.x,
            y: place.y,
        }
    }

    /// The corner that keeps a menu of this size in a window of that one, as near to the point as it can.
    #[must_use]
    pub fn within(self, window: (f64, f64), (width, height): (f64, f64)) -> Self {
        let fit =
            |at: f64, room: f64, size: f64| at.min(room - size - EDGE_GAP_PX).max(EDGE_GAP_PX);
        Self {
            x: fit(self.x, window.0, width),
            y: fit(self.y, window.1, height),
        }
    }
}

/// Moves the menu into the window before it is painted. Each menu has its own length, and each language its width.
fn keep_in_window(menu: &ElementRef, position: MenuPoint) {
    let menu = menu.get();
    let Some(menu) = menu.as_ref().and_then(|menu| menu.dyn_ref::<HtmlElement>()) else {
        return;
    };
    let size = (menu.offset_width().into(), menu.offset_height().into());
    let corner = position.within(window_size(), size);
    for (name, at) in [("left", corner.x), ("top", corner.y)] {
        // Fails only for a name that is none.
        let _ = menu.style().set_property(name, &format!("{at}px"));
    }
}

/// A press outside it and Escape close it. Both are heard after every element, so what stops the event keeps the
/// menu open.
#[component]
pub fn SidebarMenu(
    position: MenuPoint,
    onclose: EventHandler<()>,
    test_id: &'static str,
    children: Element,
) -> Element {
    let menu = use_element_ref();
    use_document_bubble(true, "mousedown", {
        let menu = menu.clone();
        move |event| {
            let target = target_node(&event);
            if menu
                .get()
                .is_some_and(|menu| !menu.contains(target.as_ref()))
            {
                onclose.call(());
            }
        }
    });
    use_document_bubble(true, "keydown", move |event| {
        if is_key(&event, "Escape") {
            onclose.call(());
        }
    });
    use_effect_on(position, {
        let menu = menu.clone();
        move |position: &MenuPoint| keep_in_window(&menu, *position)
    });
    rsx! {
        div {
            onmounted: move |event| menu.keep(&event),
            role: "menu",
            "data-testid": test_id,
            // Else a click on the menu's own padding would close a task window behind it.
            "data-dismissable-layer": "true",
            class: "fixed bg-surface-raised border border-edge rounded-md shadow-lg z-50 py-1 min-w-[160px] overlay-popover-in",
            style: "left:{position.x}px;top:{position.y}px;transform-origin:top left",
            {children}
        }
    }
}

#[component]
pub fn SidebarMenuItem(
    icon: IconData,
    #[props(into, default)] label: String,
    onselect: EventHandler<()>,
    #[props(default)] disabled: bool,
    /// Its tip while it is disabled.
    disabled_reason: Option<String>,
    #[props(default)] danger: bool,
    test_id: Option<&'static str>,
    /// What it says when that is more than a `label`.
    children: Element,
) -> Element {
    let (tone, icon_class) = if danger {
        (DANGER_TONE_CLASS, "flex-shrink-0")
    } else {
        (ITEM_TONE_CLASS, "flex-shrink-0 text-fg-faint")
    };
    rsx! {
        Tooltip {
            label: tip_label(disabled, disabled_reason.as_deref(), None),
            prefers_right: true,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    role: "menuitem",
                    disabled,
                    onclick: move |_| onselect.call(()),
                    class: "{ITEM_CLASS} {tone}",
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0, class: icon_class }
                    span { class: "min-w-0 truncate",
                        {label.clone()}
                        {children.clone()}
                    }
                }
            },
        }
    }
}

#[component]
pub fn SidebarMenuDivider() -> Element {
    rsx! {
        div { class: "border-t border-edge my-1" }
    }
}

/// An item that opens a second list beside the menu, for the pointer, a click or the keyboard.
#[component]
pub fn SidebarMenuFlyout(
    icon: IconData,
    #[props(into)] label: String,
    test_id: &'static str,
    children: Element,
) -> Element {
    let mut open = use_signal(|| false);
    let row = use_element_ref();
    let flyout = use_element_ref();
    let options = PopoverOptions {
        mode: PopoverMode::Flyout,
        ..PopoverOptions::default()
    };
    use_popover_position(&row, &flyout, open(), options);
    let look = if open() { "bg-surface-hover" } else { "" };
    rsx! {
        div {
            onmounted: move |event| row.keep(&event),
            class: "relative",
            onmouseenter: move |_| open.set(true),
            onmouseleave: move |_| open.set(false),
            button {
                r#type: "button",
                role: "menuitem",
                "aria-haspopup": "menu",
                "aria-expanded": "{open}",
                onclick: move |_| open.set(true),
                class: "{ITEM_CLASS} {ITEM_TONE_CLASS} {look}",
                "data-testid": test_id,
                Icon { icon, size: 14.0, class: "flex-shrink-0 text-fg-faint" }
                span { class: "flex-1 min-w-0 truncate", {label} }
                Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "flex-shrink-0 text-fg-faint" }
            }
            if open() {
                div {
                    onmounted: move |event| flyout.keep(&event),
                    role: "menu",
                    "data-testid": "{test_id}-list",
                    class: "absolute bg-surface-raised border border-edge rounded-md shadow-lg z-50 py-1 min-w-[160px] max-w-[240px] max-h-[320px] overflow-y-auto",
                    {children}
                }
            }
        }
    }
}
