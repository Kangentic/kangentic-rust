//! What the three menus at the pointer have in common.

use dioxus::prelude::*;
use kangentic_ui_common::page::{
    ElementRef, is_key, stop, target_node, use_document_bubble, use_element_ref, window_size,
};

pub(super) const MENU_CLASS: &str = "fixed bg-surface-raised border border-edge rounded-md shadow-lg z-50 py-1 min-w-[160px] overlay-popover-in";
pub(super) const ITEM_CLASS: &str = "flex items-center gap-2 w-full px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover transition-colors text-left";
pub(super) const DELETE_CLASS: &str = "flex items-center gap-2 w-full px-3 py-1.5 text-sm text-red-400 hover:bg-red-400/10 transition-colors text-left";

/// The menus are taken to be this wide.
const MENU_WIDTH: f64 = 200.0;

/// A place in the window: `clientX` and `clientY`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuPosition {
    pub x: f64,
    pub y: f64,
}

impl MenuPosition {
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

    /// Moves a menu left and up just enough to keep it in a window of this size.
    #[must_use]
    pub fn within(self, (window_width, window_height): (f64, f64), menu_height: f64) -> Self {
        Self {
            x: self.x.min(window_width - MENU_WIDTH),
            y: self.y.min(window_height - menu_height),
        }
    }

    pub(super) fn in_window(self, menu_height: f64) -> Self {
        self.within(window_size(), menu_height)
    }
}

/// Closes the menu for a press outside it and for Escape. Both are heard after every element, so what stops
/// the event keeps the menu open.
pub(super) fn use_menu_that_closes(onclose: EventHandler<()>) -> ElementRef {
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
    menu
}
