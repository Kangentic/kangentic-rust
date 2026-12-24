//! What a press on a title bar hit.

use kangentic_ui_common::page::ElementRef;
use wasm_bindgen::JsCast;

/// What a press on the title bar may hit without moving the window.
const INTERACTIVE: &str = "button, a, input, textarea, select, [role=\"button\"], [role=\"menuitem\"], [contenteditable=\"true\"], [data-no-drag]";

/// Whether an event hit something in the title bar that has a use for it: `isInteractiveTarget`.
///
/// Kept from the original: a menu is not in the title bar's element, so a press in the menu counts as one on the
/// bar itself.
pub(super) fn is_interactive(event: Option<web_sys::Event>, title_bar: &ElementRef) -> bool {
    let target = event
        .and_then(|event| event.target())
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    let interactive = target.and_then(|target| target.closest(INTERACTIVE).ok()?);
    interactive.is_some_and(|interactive| title_bar.contains(Some(&interactive)))
}
