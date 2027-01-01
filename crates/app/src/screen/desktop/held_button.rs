//! The mouse button that is held while something moves under the pointer, where WebKit draws the page. When a pull
//! changes the layout, another element can come under the pointer. WebKit tells the page so with a `pointerover` that
//! says no button is held. Chromium says there which one is. The gate of the terminals ends a pull at such an event,
//! because the button may have been let go outside the page, so an edge stopped halfway while it was still pulled.
//!
//! The page hears nothing of a `pointerover` that contradicts the press before it. When the button was let go without
//! the page, the first move says so too, and the gate hears that.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_common::page::{self, Listener};
use wasm_bindgen::JsCast as _;
use web_sys::{Event, PointerEvent};

use super::title_bar_drag::is_webkit;

/// All that say truly which buttons are held.
const TRUE: [&str; 4] = ["pointerdown", "pointermove", "pointerup", "pointercancel"];

/// The primary button, in `MouseEvent.buttons`.
fn is_held(event: &Event) -> bool {
    event
        .dyn_ref::<PointerEvent>()
        .is_some_and(|event| event.buttons() & 1 != 0)
}

/// Hears the pointer for as long as what comes back is kept. None where the browser tells the truth. It has to listen
/// before anything that is pulled does, because listeners of the window run in their order.
pub fn keep_held_button() -> Option<Vec<Listener>> {
    let window = page::window()?;
    if !is_webkit() {
        return None;
    }
    let held = Rc::new(Cell::new(false));
    let mut listeners = Vec::from(TRUE.map(|name| {
        let held = Rc::clone(&held);
        Listener::capture(&window, name, move |event| held.set(is_held(&event)))
    }));
    listeners.push(Listener::capture(&window, "pointerover", move |event| {
        if held.get() && !is_held(&event) {
            event.stop_immediate_propagation();
        }
    }));
    Some(listeners)
}
