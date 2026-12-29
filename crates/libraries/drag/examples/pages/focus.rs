//! Whether a key moved the focus to where it is. The app has the same as `KeyboardIntent`, and hands it in too.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use web_sys::{Element, Event, KeyboardEvent};

#[derive(Default)]
struct Known {
    /// A Tab or an arrow key is on its way, and the focus that follows is its doing.
    is_key_pending: Cell<bool>,
    by_keyboard: RefCell<Option<Element>>,
}

pub struct FocusWay(Rc<Known>);

/// Listens for as long as the page is there.
fn listen(name: &str, call: impl FnMut(Event) + 'static) {
    let call = Closure::<dyn FnMut(Event)>::new(call);
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        let call = call.as_ref().unchecked_ref();
        let _ = document.add_event_listener_with_callback_and_bool(name, call, true);
    }
    call.forget();
}

impl FocusWay {
    pub fn follow() -> Self {
        let known = Rc::new(Known::default());
        let keys = Rc::clone(&known);
        listen("keydown", move |event| {
            let key = event.dyn_ref::<KeyboardEvent>().map(KeyboardEvent::key);
            if !key.is_some_and(|key| key == "Tab" || key.starts_with("Arrow")) {
                return;
            }
            keys.is_key_pending.set(true);
            let keys = Rc::clone(&keys);
            let expired = Closure::once_into_js(move || keys.is_key_pending.set(false));
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback(expired.unchecked_ref());
            }
        });
        let focus = Rc::clone(&known);
        listen("focusin", move |event| {
            let target = event.target().and_then(|target| target.dyn_into().ok());
            let is_known = *focus.by_keyboard.borrow() == target;
            if focus.is_key_pending.get() {
                focus.by_keyboard.replace(target);
            } else if !is_known {
                focus.by_keyboard.take();
            }
        });
        let presses = Rc::clone(&known);
        listen("pointerdown", move |_| drop(presses.by_keyboard.take()));
        Self(known)
    }

    pub fn was_by_keyboard(&self, element: &Element) -> bool {
        self.0.by_keyboard.borrow().as_ref() == Some(element)
    }
}
