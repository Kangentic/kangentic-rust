//! What this crate asks of the browser by itself.

use kangentic_ui_common::page::{WebEvent, window, window_size};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AddEventListenerOptions, Element, EventTarget, HtmlElement, HtmlInputElement};

/// Puts a text in the clipboard: `navigator.clipboard.writeText(text)`. The call writes, not the first poll.
/// `false` when the browser refused, or with no page.
pub fn copy_text(text: &str) -> impl Future<Output = bool> + 'static {
    let written = window().map(|window| JsFuture::from(window.navigator().clipboard().write_text(text)));
    async move {
        match written {
            Some(written) => written.await.is_ok(),
            None => false,
        }
    }
}

/// The height of the screen, or of the window where that is higher.
pub fn tallest_window() -> f64 {
    let screen = window().and_then(|window| window.screen().ok());
    let screen = screen
        .and_then(|screen| screen.height().ok())
        .map_or(0.0, f64::from);
    screen.max(window_size().1)
}

/// The text the user has marked.
pub fn selected_text() -> String {
    let selection = window().and_then(|window| window.get_selection().ok().flatten());
    selection.map_or_else(String::new, |selection| selection.to_string().into())
}

/// What a copy puts in the clipboard, in place of what was marked.
pub fn put_copied_text(event: &dioxus::prelude::ClipboardEvent, text: &str) {
    let event = event
        .web()
        .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok());
    if let Some(clipboard) = event.and_then(|event| event.clipboard_data()) {
        // Fails only outside a copy, which this is in.
        let _ = clipboard.set_data("text/plain", text);
    }
}

/// Scrolls an element. `web_sys` drops the fraction.
pub fn set_scroll_top(element: &Element, top: f64) {
    // Fails only on a frozen object, which an element is not.
    let _ = js_sys::Reflect::set(element, &"scrollTop".into(), &top.into());
}

/// Takes the keyboard away from an element.
pub fn blur(element: &Element) {
    if let Some(element) = element.dyn_ref::<HtmlElement>() {
        // Fails only for an element that is not in a page.
        let _ = element.blur();
    }
}

/// Marks all of a text field.
pub fn select_all(field: &Element) {
    if let Some(field) = field.dyn_ref::<HtmlInputElement>() {
        field.select();
    }
}

/// Keeps the pointer's events on an element until the button goes up, wherever the pointer is.
pub fn capture_pointer(element: &Element, pointer_id: i32) {
    // Fails for a pointer that has just left the page. Then the drag ends at the edge of the element.
    let _ = element.set_pointer_capture(pointer_id);
}

/// Listens without a say in what the event does, so the page scrolls without waiting for it. For a handler that
/// reads no signal.
pub struct PassiveListener {
    target: EventTarget,
    name: &'static str,
    handler: Closure<dyn FnMut()>,
}

impl PassiveListener {
    pub fn new(target: &EventTarget, name: &'static str, call: impl FnMut() + 'static) -> Self {
        let handler = Closure::<dyn FnMut()>::new(call);
        let options = AddEventListenerOptions::new();
        options.set_passive(true);
        // Fails only for a handler that is not a function.
        let _ = target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            handler.as_ref().unchecked_ref(),
            &options,
        );
        Self {
            target: target.clone(),
            name,
            handler,
        }
    }
}

impl Drop for PassiveListener {
    fn drop(&mut self) {
        let handler = self.handler.as_ref().unchecked_ref();
        let _ = self
            .target
            .remove_event_listener_with_callback(self.name, handler);
    }
}
