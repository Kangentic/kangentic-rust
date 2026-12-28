//! The library's own styles, which the app's styles build on.

use kangentic_ui_common::page;

const STYLES: &str = include_str!("flow.css");
const STYLES_ID: &str = "workflow-flow-styles";

/// Puts the styles in the page, once. They go in before the canvas is drawn, because it measures its cards, and at
/// the end of the head, because the layer they are in has to come after those of the app.
pub(super) fn add_styles() {
    let Some(document) = page::document() else {
        return;
    };
    if document.get_element_by_id(STYLES_ID).is_some() {
        return;
    }
    let (Some(head), Ok(style)) = (document.head(), document.create_element("style")) else {
        return;
    };
    style.set_id(STYLES_ID);
    style.set_text_content(Some(STYLES));
    // Fails only for an element that cannot be in a head.
    let _ = head.append_child(&style);
}
