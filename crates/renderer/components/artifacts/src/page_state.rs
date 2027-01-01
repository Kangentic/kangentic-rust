//! What the shared rules about keys and motion say of the window's own page.

use kangentic_ui_board::browser_page::{BrowserElement, BrowserPage};
use kangentic_ui_common::page;
use kangentic_ui_utils_board::input::escape_ownership;
use kangentic_ui_utils_text::look::motion_reduced::{self, NO_MOTION_CLASS};
use wasm_bindgen::JsCast;

use crate::app::Elsewhere;

/// Whether an Escape is for something else that is open.
pub(crate) fn escape_owned_elsewhere(event: &web_sys::Event) -> bool {
    let target = event.target().and_then(|target| target.dyn_into().ok());
    let target = target.map(BrowserElement);
    escape_ownership::escape_owned_elsewhere(
        &BrowserPage,
        event.default_prevented(),
        target.as_ref(),
    )
}

/// Whether a key is for something else that is open: `escapeOwnedElsewhere(event) || isAnyOverlayOpen()`.
pub(crate) fn is_key_taken(elsewhere: &dyn Elsewhere, event: &web_sys::Event) -> bool {
    escape_owned_elsewhere(event) || elsewhere.is_any_overlay_open()
}

/// Whether the person wants no movement.
pub(crate) fn motion_reduced() -> bool {
    let Some(root) = page::document().and_then(|document| document.document_element()) else {
        return true;
    };
    motion_reduced::motion_reduced(root.class_list().contains(NO_MOTION_CLASS), || {
        let query =
            page::window().map(|window| window.match_media("(prefers-reduced-motion: reduce)"));
        query
            .and_then(|query| query.ok().flatten())
            .is_some_and(|query| query.matches())
    })
}
