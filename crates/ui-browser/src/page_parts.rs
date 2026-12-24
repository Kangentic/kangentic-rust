//! What the pane asks of the page beside `kangentic_ui_common::page`.

use kangentic_ui_common::page;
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

/// What the page keeps between runs. A page can have none.
pub fn local_storage() -> Option<Storage> {
    page::window()?.local_storage().ok().flatten()
}
