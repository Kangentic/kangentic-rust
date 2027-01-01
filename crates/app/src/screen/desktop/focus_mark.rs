//! The mark of what has the focus (`:focus-visible`), where WebKit draws the page. Chromium also shows it when a script
//! moves the focus after a key. WebKit does not when the focus before came from the mouse, so a menu that was opened
//! with the mouse did not show which row the arrow keys had reached. A script may ask for the mark itself, and the page
//! does so for every focus that follows a key.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::{Array, Function, Object, Proxy, Reflect};
use kangentic_ui_common::page::{self, Listener};
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::Window;

use super::title_bar_drag::is_webkit;

/// Hears the keys for as long as what comes back is kept. None where the browser does it by itself.
pub fn mark_focus_by_key() -> Option<[Listener; 2]> {
    let window = page::window()?;
    if !is_webkit() {
        return None;
    }
    let is_by_key = Rc::new(Cell::new(false));
    let (keys, presses) = (Rc::clone(&is_by_key), Rc::clone(&is_by_key));
    // Fails only where `HTMLElement` is not the browser's own, and then WebKit's rule stays.
    let _ = ask_at_every_focus(&window, is_by_key);
    Some([
        Listener::capture(&window, "keydown", move |_| keys.set(true)),
        Listener::capture(&window, "pointerdown", move |_| presses.set(false)),
    ])
}

/// Stands before `HTMLElement.prototype.focus`, because the parts of the page call it in many places.
fn ask_at_every_focus(window: &Window, is_by_key: Rc<Cell<bool>>) -> Result<(), JsValue> {
    let element = Reflect::get(window, &"HTMLElement".into())?;
    let prototype = Reflect::get(&element, &"prototype".into())?;
    let focus: Function = Reflect::get(&prototype, &"focus".into())?.dyn_into()?;
    let call = move |focus: Function, element: JsValue, given: Array| {
        if is_by_key.get() {
            let options = Object::new();
            if let Ok(wanted) = given.get(0).dyn_into::<Object>() {
                Object::assign(&options, &wanted);
            }
            Reflect::set(&options, &"focusVisible".into(), &true.into())?;
            given.set(0, options.into());
        }
        Reflect::apply(&focus, &element, &given)
    };
    let call = Closure::<dyn Fn(Function, JsValue, Array) -> Result<JsValue, JsValue>>::new(call);
    let handler = Object::new();
    Reflect::set(&handler, &"apply".into(), &call.into_js_value())?;
    Reflect::set(&prototype, &"focus".into(), &Proxy::new(&focus, &handler))?;
    Ok(())
}
