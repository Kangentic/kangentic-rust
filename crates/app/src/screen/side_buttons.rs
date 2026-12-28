//! The buttons at the side of a mouse, back and forward, where WebKit draws the page. WebKit says nothing of them. The
//! window's library tells the page of each with a `mousedown` and a `mouseup` of its own, and with no pointer event. The
//! shortcuts, the way back out of a workflow and the button that is held to dictate all hear pointer events, as Chromium
//! gives them. So the page makes those here, each before its mouse event.
//!
//! While such a button is held, the events of WebKit itself do not count it in `buttons`, and the first movement would say
//! that it was let go. They get the held ones added.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::{Object, Reflect};
use kangentic_ui_common::page::{self, Listener};
use wasm_bindgen::JsCast as _;
use web_sys::{Event, MouseEvent, PointerEvent, PointerEventInit};

use super::title_bar_drag::is_webkit;

/// What says which buttons are held.
const TELLS: [&str; 7] = [
    "pointerdown",
    "pointermove",
    "pointerover",
    "pointerup",
    "mousedown",
    "mousemove",
    "mouseup",
];

/// The bit in `MouseEvent.buttons` of a button at the side, and none for another button.
fn side_bit(button: i16) -> Option<u16> {
    match button {
        3 => Some(8),
        4 => Some(16),
        _ => None,
    }
}

/// GTK tells of the second press of a double click twice, and the library passes both on. Nobody lets go of a button and
/// presses it again within this time, so what comes sooner is the same press.
const SAME_PRESS_MS: f64 = 50.0;

#[derive(Default)]
struct Side {
    held: Cell<u16>,
    pressed_at: Cell<f64>,
    /// Those whose press the page took. As in a browser it then hears no mouse event of them.
    taken: Cell<u16>,
}

/// Hears it for as long as what comes back is kept. None where the browser gives pointer events by itself. It has to
/// listen before all others, because listeners of the window run in their order.
pub fn give_side_buttons() -> Option<Vec<Listener>> {
    let window = page::window()?;
    if !is_webkit() {
        return None;
    }
    let side = Rc::new(Side::default());
    let mut listeners = Vec::from(TELLS.map(|name| {
        let side = Rc::clone(&side);
        Listener::capture(&window, name, move |event| {
            add_held(&event, side.held.get())
        })
    }));
    for (name, is_press) in [("mousedown", true), ("mouseup", false)] {
        let side = Rc::clone(&side);
        listeners.push(Listener::capture(&window, name, move |event| {
            side.hear(&event, is_press);
        }));
    }
    Some(listeners)
}

/// Counts the held ones in an event of WebKit.
fn add_held(event: &Event, held: u16) {
    let Some(told) = event.dyn_ref::<MouseEvent>() else {
        return;
    };
    if held == 0 || !event.is_trusted() {
        return;
    }
    let all = Object::new();
    // Neither fails: both objects are the page's own and not frozen.
    let _ = Reflect::set(&all, &"value".into(), &(told.buttons() | held).into());
    let _ = Reflect::define_property(told, &"buttons".into(), &all);
}

impl Side {
    fn hear(&self, event: &Event, is_press: bool) {
        // One of WebKit's own had its pointer event already.
        let Some(told) = event
            .dyn_ref::<MouseEvent>()
            .filter(|_| !event.is_trusted())
        else {
            return;
        };
        let Some(bit) = side_bit(told.button()) else {
            return;
        };
        if is_press {
            let since = event.time_stamp() - self.pressed_at.replace(event.time_stamp());
            // One whose release got lost counts again.
            if self.held.get() & bit != 0 && since < SAME_PRESS_MS {
                event.prevent_default();
                event.stop_immediate_propagation();
                return;
            }
        }
        let others = told.buttons() & !bit;
        let name = match (is_press, others) {
            (true, 0) => "pointerdown",
            (false, 0) => "pointerup",
            // Only the first press and the last release have a name of their own.
            _ => "pointermove",
        };
        if is_press {
            self.held.set(self.held.get() | bit);
        } else {
            self.held.set(self.held.get() & !bit);
        }
        let goes_on = pointer_event(name, told).is_none_or(|pointer| {
            let Some(target) = event.target() else {
                return true;
            };
            target.dispatch_event(&pointer).unwrap_or(true)
        });
        if is_press && !goes_on {
            self.taken.set(self.taken.get() | bit);
        }
        if self.taken.get() & bit != 0 {
            event.prevent_default();
            event.stop_immediate_propagation();
            if !is_press {
                self.taken.set(self.taken.get() & !bit);
            }
        }
    }
}

fn pointer_event(name: &str, told: &MouseEvent) -> Option<PointerEvent> {
    let given = PointerEventInit::new();
    given.set_bubbles(true);
    given.set_cancelable(true);
    given.set_composed(true);
    given.set_pointer_id(1);
    given.set_pointer_type("mouse");
    given.set_is_primary(true);
    given.set_button(told.button());
    given.set_buttons(told.buttons());
    given.set_client_x(told.client_x());
    given.set_client_y(told.client_y());
    given.set_screen_x(told.screen_x());
    given.set_screen_y(told.screen_y());
    given.set_ctrl_key(told.ctrl_key());
    given.set_shift_key(told.shift_key());
    given.set_alt_key(told.alt_key());
    given.set_meta_key(told.meta_key());
    PointerEvent::new_with_event_init_dict(name, &given).ok()
}
