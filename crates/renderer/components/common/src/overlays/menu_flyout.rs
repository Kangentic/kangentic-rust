//! A list that a row of a menu opens beside the menu (`menu-flyout.ts` of 0.77.0).
//!
//! It is drawn at the end of the page, because a menu that is taller than the window scrolls and would cut it off. So
//! the browser counts it as outside of its menu: a press in it would close the menu, and the pointer on its way there
//! would leave the row. Whoever listens for either asks here.

use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, MouseEvent, Node};

use crate::page::{self, ElementRef};

/// Whether an element lies in the list that a row of a menu opened.
#[must_use]
pub fn is_in_menu_flyout(node: Option<&Node>) -> bool {
    let element = node.and_then(|node| match node.dyn_ref::<WebElement>() {
        Some(element) => Some(element.clone()),
        None => node.parent_element(),
    });
    // Refused only for a selector that is none.
    element.is_some_and(|element| matches!(element.closest("[data-menu-flyout]"), Ok(Some(_))))
}

/// [`page::use_outside_press`] for a menu whose rows can open such a list.
pub fn use_press_outside_menu<const COUNT: usize>(
    active: bool,
    inside: [&ElementRef; COUNT],
    mut close: impl FnMut() + 'static,
) {
    let inside = inside.map(Clone::clone);
    page::use_document_capture(active, "mousedown", move |event| {
        let target = page::target_node(&event);
        let target = target.as_ref();
        if !inside.iter().any(|element| element.contains(target)) && !is_in_menu_flyout(target) {
            close();
        }
    });
}

/// Calls `leave` when the pointer goes from this element, or from the list it opened, to somewhere else.
///
/// It is React's `onMouseLeave` of an element that holds a portal. Dioxus has the browser's own `mouseleave`, which also
/// comes on the way into the list.
pub fn use_leave_with_flyout(
    active: bool,
    element: &ElementRef,
    mut leave: impl FnMut() + 'static,
) {
    let element = element.clone();
    page::use_document_capture(active, "mouseout", move |event| {
        let is_inside = |node: Option<&Node>| element.contains(node) || is_in_menu_flyout(node);
        let to = event
            .dyn_ref::<MouseEvent>()
            .and_then(|event| event.related_target()?.dyn_into::<Node>().ok());
        if is_inside(page::target_node(&event).as_ref()) && !is_inside(to.as_ref()) {
            leave();
        }
    });
}
