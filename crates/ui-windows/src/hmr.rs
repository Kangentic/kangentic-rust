//! What a drag that a live update cut short leaves on the page.

use kangentic_ui_common::page;
use wasm_bindgen::JsCast;

/// `clearSnapPreviewDom`
pub fn clear_snap_preview_dom() {
    let Some(document) = page::window().and_then(|window| window.document()) else {
        return;
    };
    let clear = |selector: &str, property: &str, value: &str| {
        // Fails only for a selector that does not read.
        let Ok(found) = document.query_selector_all(selector) else {
            return;
        };
        for element in (0..found.length()).filter_map(|index| found.item(index)) {
            if let Some(element) = element.dyn_ref::<web_sys::HtmlElement>() {
                let _ = element.style().set_property(property, value);
            }
        }
    };
    clear(".snap-zone-active", "display", "none");
    clear("[data-testid^=\"window-frame-\"]", "transform", "");
    clear("body", "user-select", "");
}
