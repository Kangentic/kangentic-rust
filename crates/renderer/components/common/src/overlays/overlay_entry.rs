//! A dialog's place among the open overlays: `useRegisterOpenOverlay` of
//! `src/renderer/utils/overlay-gate.ts`. The gate itself is in `ui-utils-board`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_utils_board::input::overlay_gate::OverlayEntry;

use crate::outside::use_outside;

/// Counts the component as an open overlay while it is in the page and `active`. Ask the entry whether it is
/// on top.
pub fn use_register_open_overlay(active: bool) -> Rc<OverlayEntry> {
    let outside = use_outside();
    let entry = use_hook(|| Rc::new(outside.overlay_gate().create_overlay_entry()));
    let closing = entry.clone();
    let shown = entry.clone();
    use_effect(use_reactive!(|active| {
        if active {
            shown.open();
        } else {
            shown.deactivate();
        }
    }));
    use_drop(move || closing.close());
    entry
}
