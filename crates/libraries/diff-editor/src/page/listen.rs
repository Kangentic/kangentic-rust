//! Browser events that stop when their holder goes away. `ui-common` has the like for components. This crate has no
//! `dioxus` in it, so it has its own.

use std::cell::RefCell;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{AddEventListenerOptions, EventTarget};

use super::Error;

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
    run: Closure<dyn Fn(web_sys::Event)>,
}

impl Listener {
    /// The same as [`Listener::on`], for a caller that hands errors on.
    pub(super) fn new<E: JsCast>(
        target: &EventTarget,
        name: &'static str,
        order: Order,
        run: impl FnMut(&E) + 'static,
    ) -> Result<Self, Error> {
        Ok(Self::on(target, name, order, run))
    }

    pub(super) fn on<E: JsCast>(
        target: &EventTarget,
        name: &'static str,
        order: Order,
        run: impl FnMut(&E) + 'static,
    ) -> Self {
        let run = RefCell::new(run);
        let run = Closure::<dyn Fn(web_sys::Event)>::new(move |event: web_sys::Event| {
            // Where a listener moves the focus, the browser tells it of that before it is done. It knows already.
            if let Ok(mut run) = run.try_borrow_mut() {
                // The name says which kind of event it is.
                run(event.unchecked_ref());
            }
        });
        let options = AddEventListenerOptions::new();
        options.set_capture(order == Order::First);
        if order == Order::Holding {
            options.set_passive(false);
        }
        // It only fails for what is no function.
        let _ = target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            run.as_ref().unchecked_ref(),
            &options,
        );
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
