//! The menu that the keyboard asks for, with Shift+F10 or the key made for it, where WebKit draws the page. WebKit aims
//! at the lower left corner of what has the focus, and tells what is drawn there. Round corners leave that corner free,
//! so a card never heard it. Chromium tells what has the focus, at the middle of it.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_common::page::{self, Listener};
use wasm_bindgen::JsCast;
use web_sys::{Event, KeyboardEvent, MouseEvent, MouseEventInit};

use super::title_bar_drag::is_webkit;

/// Hears it for as long as what comes back is kept. None where the browser does it by itself.
pub fn aim_keyboard_menu() -> Option<[Listener; 3]> {
    let window = page::window()?;
    if !is_webkit() {
        return None;
    }
    let is_by_key = Rc::new(Cell::new(false));
    let (keys, presses) = (Rc::clone(&is_by_key), Rc::clone(&is_by_key));
    Some([
        Listener::capture(&window, "keydown", move |event| {
            keys.set(asks_for_menu(&event))
        }),
        Listener::capture(&window, "pointerdown", move |_| presses.set(false)),
        Listener::capture(&window, "contextmenu", move |event| {
            if is_by_key.take() {
                aim(&event);
            }
        }),
    ])
}

fn asks_for_menu(event: &Event) -> bool {
    event.dyn_ref::<KeyboardEvent>().is_some_and(|event| {
        let key = event.key();
        key == "ContextMenu" || (key == "F10" && event.shift_key())
    })
}

fn aim(event: &Event) {
    let Some(focused) = page::focused() else {
        return;
    };
    // In a text both open it at the caret. With no focus at all, both open it in the corner of the page.
    if focused.matches("body, :read-write").unwrap_or(true) {
        return;
    }
    event.stop_immediate_propagation();
    event.prevent_default();
    let (width, height) = page::window_size();
    let place = focused.get_bounding_client_rect();
    let given = MouseEventInit::new();
    given.set_bubbles(true);
    given.set_cancelable(true);
    given.set_composed(true);
    given.set_view(page::window().as_ref());
    given.set_client_x(middle_inside(place.left(), place.right(), width));
    given.set_client_y(middle_inside(place.top(), place.bottom(), height));
    if let Ok(menu) = MouseEvent::new_with_mouse_event_init_dict("contextmenu", &given) {
        // Fails only for an event that is already on its way.
        let _ = focused.dispatch_event(&menu);
    }
}

/// The middle of what lies between 0 and the end of the window, in whole pixels.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a place in a window is far below the limit"
)]
fn middle_inside(from: f64, to: f64, end: f64) -> i32 {
    f64::midpoint(from.clamp(0.0, end), to.clamp(0.0, end)) as i32
}
