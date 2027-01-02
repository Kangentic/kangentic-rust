//! What a project's or a board's row, its picture under the pointer and the place it will drop into have in common.

use dioxus::prelude::*;
use dioxus::web::WebEventExt as _;
use kangentic_ui_common::page::target_node;
use wasm_bindgen::JsCast;
use web_sys::Element as WebElement;

/// The box of a row. Its tint stops 2px short of its top and bottom, at a border the background does not paint
/// under. So two tints stay apart, and the space still takes the click and is measured by a drag.
pub const SIDEBAR_ROW_CLASS: &str = "mx-1 border-y-2 border-transparent bg-clip-padding rounded-[6px/8px] py-1.5 pr-1 text-left text-sm";

/// Around the rows of a group, so that the first and the last tint keep the same distance from its header.
pub const SIDEBAR_ROW_LIST_CLASS: &str = "py-0.5";

/// Where a project's name starts.
#[must_use]
pub const fn project_row_indent(is_grouped: bool) -> &'static str {
    if is_grouped { "pl-[31px]" } else { "pl-[23px]" }
}

/// Where a board's name starts, one step in from its project's.
#[must_use]
pub const fn board_row_indent(is_grouped: bool) -> &'static str {
    if is_grouped { "pl-[39px]" } else { "pl-[31px]" }
}

#[must_use]
pub const fn project_name_class(is_selected: bool) -> &'static str {
    if is_selected {
        "font-semibold text-fg-secondary"
    } else {
        "font-medium text-fg-tertiary"
    }
}

#[must_use]
pub const fn board_name_class(is_selected: bool) -> &'static str {
    if is_selected {
        "font-semibold text-fg-secondary"
    } else {
        "font-normal"
    }
}

/// What tells a row from everything in it.
const ROW_MARK: &str = "data-active";

/// Enter and Space on a row do what a click does. A key on a button in the row is that button's.
pub(super) fn activate_row_on_key(event: &KeyboardEvent, activate: impl FnOnce()) {
    let is_row_key = match event.key() {
        Key::Enter => true,
        Key::Character(typed) => typed == " ",
        _ => false,
    };
    let target = event
        .try_as_web_event()
        .and_then(|event| target_node(&event));
    let target = target.and_then(|target| target.dyn_into::<WebElement>().ok());
    if is_row_key && target.is_none_or(|target| target.has_attribute(ROW_MARK)) {
        // Space would scroll the list.
        event.prevent_default();
        activate();
    }
}
