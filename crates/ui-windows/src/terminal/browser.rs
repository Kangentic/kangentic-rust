//! The gate's window in a real page.

use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_helpers_text::page::Microtasks;
use kangentic_ui_stores_board::Subscription;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::manager_resize_gate::{GateEvent, GatePage, GatePointer};

#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserWindow;

impl GatePage for BrowserWindow {
    fn listen(&self, event: GateEvent, run: Box<dyn Fn(Option<GatePointer>)>) -> Subscription {
        let Some(window) = page::window() else {
            return Subscription::new(|| ());
        };
        let call = move |event: web_sys::Event| {
            let pointer = event.dyn_ref::<web_sys::PointerEvent>();
            run(pointer.map(|event| GatePointer {
                id: event.pointer_id(),
                buttons: event.buttons(),
                button: event.button(),
            }));
        };
        let listener = if event.is_first() {
            Listener::capture(&window, event.name(), call)
        } else {
            Listener::bubble(&window, event.name(), call)
        };
        Subscription::new(move || drop(listener))
    }

    fn resize_terminals(&self) {
        if let (Some(window), Ok(event)) = (page::window(), web_sys::Event::new("terminal-panel-resize")) {
            // Fails only for an event that is being sent already.
            let _ = window.dispatch_event(&event);
        }
    }
}

impl Microtasks for BrowserWindow {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        if let Some(window) = page::window() {
            window.queue_microtask(Closure::once_into_js(run).unchecked_ref());
        }
    }
}
