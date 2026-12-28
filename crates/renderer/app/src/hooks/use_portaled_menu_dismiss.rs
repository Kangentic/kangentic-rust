//! Closes a menu that stands at the end of the page.

use dioxus::prelude::Callback;
use kangentic_ui_common::page::{self, ElementRef};

/// Calls `onclose` for a press outside the trigger and the menu, and for Escape. After Escape the trigger has
/// the keyboard again, and nothing under the menu hears the key.
pub fn use_portaled_menu_dismiss(
    open: bool,
    onclose: Callback<()>,
    trigger: &ElementRef,
    menu: &ElementRef,
) {
    page::use_outside_press(open, [trigger, menu], move || onclose.call(()));
    let trigger = trigger.clone();
    page::use_escape(open, move |event| {
        event.stop_propagation();
        onclose.call(());
        if let Some(trigger) = trigger.get() {
            page::focus(&trigger);
        }
    });
}
