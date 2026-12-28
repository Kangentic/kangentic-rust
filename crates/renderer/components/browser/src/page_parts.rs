//! What the pane asks of the page beside `kangentic_ui_common::page`.

use dioxus::prelude::MouseEvent;
use kangentic_ui_common::page::{self, WebEvent as _};
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, FocusOptions, HtmlElement, Storage};

/// `element.focus({ preventScroll: true })`
pub fn focus_in_place(element: &Element) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    if let Some(element) = element.dyn_ref::<HtmlElement>() {
        // Fails only for an element that is not in a page.
        let _ = element.focus_with_options(&options);
    }
}

/// Whether what has the keyboard is this element or is in it.
pub fn has_focus_inside(element: &Element) -> bool {
    page::focused().is_some_and(|focused| element.contains(Some(&focused)))
}

/// `clientX` and `clientY` of a mouse or a pointer. `web-sys` and `client_coordinates` cut off the fraction the browser
/// gives.
pub fn client_point(event: &Event) -> Option<(f64, f64)> {
    let read = |name: &str| js_sys::Reflect::get(event, &name.into()).ok()?.as_f64();
    Some((read("clientX")?, read("clientY")?))
}

/// Whether the mouse that leaves an element goes into one that `selector` finds. React counts a list that was moved to
/// the end of the page as inside what it was written in, and the browser does not.
pub fn goes_into(event: &MouseEvent, selector: &str) -> bool {
    let event = event
        .web()
        .and_then(|event| event.dyn_into::<web_sys::MouseEvent>().ok());
    let next = event.and_then(|event| event.related_target()?.dyn_into::<Element>().ok());
    next.is_some_and(|next| matches!(next.closest(selector), Ok(Some(_))))
}

/// What the page keeps between runs. A page can have none.
pub fn local_storage() -> Option<Storage> {
    page::window()?.local_storage().ok().flatten()
}
