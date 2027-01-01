//! The page around the terminals: the gate's window, and the elements that a layout change lands in.

use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_text::page::{Frames, Microtasks};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::{
    LAYOUT_SCOPE_ATTRIBUTE, LayoutElement,
};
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
        if let (Some(window), Ok(event)) =
            (page::window(), web_sys::Event::new("terminal-panel-resize"))
        {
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

impl Frames for BrowserWindow {
    fn request_frame(&self, run: Box<dyn FnOnce(f64)>) {
        if let Some(window) = page::window() {
            let run = Closure::once_into_js(run);
            // Fails only for a page that is not shown any more.
            let _ = window.request_animation_frame(run.unchecked_ref());
        }
    }
}

/// An element of the page, for `TerminalLayouts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageElement(pub web_sys::Element);

impl LayoutElement for PageElement {
    fn is_connected(&self) -> bool {
        self.0.is_connected()
    }

    fn contains(&self, other: &Self) -> bool {
        self.0.contains(Some(&other.0))
    }

    fn closest_layout_scope(&self) -> Option<Self> {
        let scope = self.0.closest(&format!("[{LAYOUT_SCOPE_ATTRIBUTE}]"));
        scope.ok().flatten().map(Self)
    }

    fn terminal_boxes(&self) -> Vec<[f64; 4]> {
        let boxes = page::all_in(&self.0, "[data-terminal-host], .xterm-screen");
        let place = |element: web_sys::Element| {
            let rect = element.get_bounding_client_rect();
            [rect.left(), rect.top(), rect.width(), rect.height()]
        };
        boxes.into_iter().map(place).collect()
    }

    fn trace_name(&self) -> String {
        let test_id = self.0.get_attribute("data-testid");
        test_id.unwrap_or_else(|| self.0.tag_name())
    }
}
