//! What these screens ask of the page beside `kangentic_ui_common::page`.

use kangentic_ui_common::page;
use kangentic_ui_utils_text::look::motion_reduced::motion_reduced;
use web_sys::wasm_bindgen::JsCast;
use web_sys::{Element, FocusOptions, HtmlElement};

/// `element.focus({ preventScroll: true })`
pub(crate) fn focus_in_place(element: &Element) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    if let Some(element) = element.dyn_ref::<HtmlElement>() {
        // Fails only for an element that is not in a page.
        let _ = element.focus_with_options(&options);
    }
}

/// Whether nothing is to move: the app's setting, or the computer's.
pub(crate) fn is_motion_reduced() -> bool {
    let Some(root) = page::document().and_then(|document| document.document_element()) else {
        return true;
    };
    motion_reduced(root.class_list().contains("no-motion"), || {
        let query = page::window().and_then(|window| {
            let query = window.match_media("(prefers-reduced-motion: reduce)");
            query.ok().flatten()
        });
        query.is_some_and(|query| query.matches())
    })
}
