//! What this crate asks of the browser by itself.

use dioxus::prelude::InteractionLocation;
use kangentic_ui_common::page::{WebEvent, document, window, window_size};
use kangentic_ui_utils_text::look::motion_reduced::{self, NO_MOTION_CLASS};
use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AddEventListenerOptions, Element, EventTarget, HtmlElement, HtmlInputElement};

#[wasm_bindgen]
extern "C" {
    /// `Element.animate`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, catch, js_name = animate)]
    fn animate(
        this: &Animated,
        keyframes: &JsValue,
        options: &JsValue,
    ) -> Result<Animation, JsValue>;

    type Animation;
    #[wasm_bindgen(method)]
    fn play(this: &Animation);
    #[wasm_bindgen(method)]
    fn pause(this: &Animation);
    #[wasm_bindgen(method)]
    fn cancel(this: &Animation);
    #[wasm_bindgen(method, setter, js_name = currentTime)]
    fn set_current_time(this: &Animation, milliseconds: f64);

    /// A pointer event with parts of a pixel, which `web-sys` leaves out.
    type Pointed;
    #[wasm_bindgen(method, getter, js_name = clientX)]
    fn client_x(this: &Pointed) -> f64;
    #[wasm_bindgen(method, getter, js_name = clientY)]
    fn client_y(this: &Pointed) -> f64;
}

/// Puts a text in the clipboard: `navigator.clipboard.writeText(text)`. The call writes, not the first poll.
/// `false` when the browser refused, or with no page.
pub fn copy_text(text: &str) -> impl Future<Output = bool> + 'static {
    let written =
        window().map(|window| JsFuture::from(window.navigator().clipboard().write_text(text)));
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

/// `navigator.userAgent`. Empty with no page.
pub fn user_agent() -> String {
    let user_agent = window().and_then(|window| window.navigator().user_agent().ok());
    user_agent.unwrap_or_default()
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

/// Keeps the pointer's events on an element until the button goes up, wherever the pointer is. `false` for a pointer
/// that is gone, where the browser refuses.
#[must_use]
pub fn capture_pointer(element: &Element, pointer_id: i32) -> bool {
    element.set_pointer_capture(pointer_id).is_ok()
}

/// A length in a style, as React writes a number.
pub fn px(length: f64) -> String {
    if length == 0.0 {
        "0".to_owned()
    } else {
        format!("{length}px")
    }
}

/// Listens without a say in what the event does, so the page scrolls without waiting for it. For a handler that
/// reads no signal.
pub struct PassiveListener {
    target: EventTarget,
    name: &'static str,
    handler: Closure<dyn FnMut(web_sys::Event)>,
}

impl PassiveListener {
    pub fn new(
        target: &EventTarget,
        name: &'static str,
        call: impl FnMut(web_sys::Event) + 'static,
    ) -> Self {
        let handler = Closure::<dyn FnMut(web_sys::Event)>::new(call);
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

/// Where a mouse event was, in the window.
pub fn place_of(event: &web_sys::Event) -> Option<(f64, f64)> {
    let event = event.dyn_ref::<web_sys::MouseEvent>()?;
    let event = event.unchecked_ref::<Pointed>();
    Some((event.client_x(), event.client_y()))
}

/// How far down the window a pointer event was.
pub fn client_y_of(event: &dioxus::prelude::PointerEvent) -> f64 {
    let place = event.web().and_then(|event| place_of(&event));
    place.map_or_else(|| event.client_coordinates().y, |(_, y)| y)
}

/// Whether what was clicked is a button, or in one.
pub fn is_in_button(event: &dioxus::prelude::MouseEvent) -> bool {
    let target = event.web().and_then(|event| event.target());
    let target = target.and_then(|target| target.dyn_into::<Element>().ok());
    target.is_some_and(|target| target.closest("button").ok().flatten().is_some())
}

/// Whether an animation the code itself runs is left out. With no page there is nothing to animate.
pub fn motion_reduced() -> bool {
    let (Some(window), Some(root)) = (
        window(),
        document().and_then(|page| page.document_element()),
    ) else {
        return true;
    };
    motion_reduced::motion_reduced(root.class_list().contains(NO_MOTION_CLASS), || {
        let query = window.match_media("(prefers-reduced-motion: reduce)");
        query.ok().flatten().is_some_and(|query| query.matches())
    })
}

/// A line that grows from nothing to its whole width. It is gone when it is dropped.
pub struct GrowingLine(Animation);

impl GrowingLine {
    /// It stands still at first. `None` where the page cannot animate.
    pub fn new(line: &Element, duration_ms: f64, easing: &str) -> Option<Self> {
        let frame = |transform: &str| object([("transform", transform.into())]);
        let frames = js_sys::Array::of2(&frame("scaleX(0)"), &frame("scaleX(1)"));
        let options = object([
            ("duration", duration_ms.into()),
            ("easing", easing.into()),
            ("fill", "forwards".into()),
        ]);
        let animation = line
            .unchecked_ref::<Animated>()
            .animate(&frames, &options)
            .ok()?;
        animation.pause();
        Some(Self(animation))
    }

    /// Goes to this moment, and on from there or not.
    pub fn show(&self, at_ms: f64, runs: bool) {
        self.0.set_current_time(at_ms);
        if runs {
            self.0.play();
        } else {
            self.0.pause();
        }
    }
}

impl Drop for GrowingLine {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn object<const COUNT: usize>(fields: [(&str, JsValue); COUNT]) -> JsValue {
    let object = js_sys::Object::new();
    for (name, value) in fields {
        // Fails only on a frozen object, which a new one is not.
        let _ = js_sys::Reflect::set(&object, &name.into(), &value);
    }
    object.into()
}

/// Ends after this long. It counts from the call, and with no page it is over at once.
pub fn wait(milliseconds: i32) -> impl Future<Output = ()> + 'static {
    let over = window().map(|window| {
        JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
            // Fails only for a page that is closing.
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }))
    });
    async move {
        if let Some(over) = over {
            // This promise only resolves.
            let _ = over.await;
        }
    }
}
