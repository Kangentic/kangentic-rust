//! A listener that goes away with its owner.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::convert::FromWasmAbi;
use web_sys::{AddEventListenerOptions, EventTarget};

type Remove = Box<dyn Fn(&EventTarget, &'static str)>;

pub struct Listener {
    target: EventTarget,
    name: &'static str,
    /// Owns the closure the browser calls.
    remove: Remove,
}

impl Listener {
    /// `is_passive` promises the browser that `heard` never calls `preventDefault`.
    pub fn new<E: FromWasmAbi + 'static>(
        target: &EventTarget,
        name: &'static str,
        is_passive: bool,
        heard: impl FnMut(E) + 'static,
    ) -> Self {
        let heard = Closure::<dyn FnMut(E)>::new(heard);
        let options = AddEventListenerOptions::new();
        options.set_passive(is_passive);
        // Both fail only for a target that is none.
        target
            .add_event_listener_with_callback_and_add_event_listener_options(
                name,
                heard.as_ref().unchecked_ref(),
                &options,
            )
            .ok();
        Self {
            target: target.clone(),
            name,
            remove: Box::new(move |target, name| {
                target
                    .remove_event_listener_with_callback(name, heard.as_ref().unchecked_ref())
                    .ok();
            }),
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        (self.remove)(&self.target, self.name);
    }
}
