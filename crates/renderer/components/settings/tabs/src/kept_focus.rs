//! What React does after each drawing: an element that lost the keyboard because it was moved gets it back.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page;
use kangentic_ui_kit::drag::DragId;
use kangentic_ui_stores_board::screen::use_effect_on;

/// Keeps the focus in a list whose rows change their places. The browser takes it from what is in a row that moves.
pub(crate) fn use_kept_focus(order: &[DragId]) {
    let before = use_hook(|| Rc::new(RefCell::new(None)));
    before.replace(page::focused());
    use_effect_on(order.to_vec(), move |_| {
        let is_lost = page::focused().is_none_or(|now| now.tag_name() == "BODY");
        let before = before.take();
        if let Some(before) = before.filter(|before| is_lost && before.is_connected()) {
            page::focus(&before);
        }
    });
}
