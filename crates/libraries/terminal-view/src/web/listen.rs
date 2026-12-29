//! Browser events that stop when their holder goes away.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{AddEventListenerOptions, EventTarget};

/// When a listener runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Order {
    #[default]
    Usual,
    /// Before the listeners of what is inside.
    First,
    /// The browser waits for it, so it can stop a scroll.
    Holding,
}

pub(super) struct Listener {
    target: EventTarget,
    name: &'static str,
    is_first: bool,
    run: Closure<dyn FnMut(web_sys::Event)>,
}

impl Listener {
    pub(super) fn new<E: JsCast>(
        target: &EventTarget,
        name: &'static str,
        order: Order,
        mut run: impl FnMut(&E) + 'static,
    ) -> Self {
        let run = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            // The name says which kind of event it is.
            run(event.unchecked_ref());
        });
        let options = AddEventListenerOptions::new();
        options.set_capture(order == Order::First);
        if order == Order::Holding {
            options.set_passive(false);
        }
        // The browser refuses only what is no function.
        target
            .add_event_listener_with_callback_and_add_event_listener_options(
                name,
                run.as_ref().unchecked_ref(),
                &options,
            )
            .ok();
        Self {
            target: target.clone(),
            name,
            is_first: order == Order::First,
            run,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // It can only fail when the target is gone, and then nothing calls it.
        self.target
            .remove_event_listener_with_callback_and_bool(
                self.name,
                self.run.as_ref().unchecked_ref(),
                self.is_first,
            )
            .ok();
    }
}
