//! What the pane asks of the page beside `kangentic_ui_common::page`.

use kangentic_ui_common::page;
use wasm_bindgen::JsCast;
use web_sys::{Element, FocusOptions, HtmlElement, Storage};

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

/// What the page keeps between runs. A page can have none.
pub fn local_storage() -> Option<Storage> {
    page::window()?.local_storage().ok().flatten()
}
