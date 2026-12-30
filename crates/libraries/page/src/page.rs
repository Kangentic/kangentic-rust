//! What the components ask of the page. No decisions in here.
//!
//! A test runs natively, where there is no page. There [`window`] is `None`, and the rest does nothing.
//!
//! What a browser calls back runs outside Dioxus, where a signal cannot be written. So each `call` here is
//! run in the component that handed it over.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{Runtime, ScopeId, spawn_forever};
use dioxus::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    AddEventListenerOptions, Document, Element as WebElement, EventTarget, HtmlElement,
    HtmlTextAreaElement, IntersectionObserver, IntersectionObserverEntry, ResizeObserver,
    ResizeObserverEntry, ResizeObserverSize, Window,
};

use crate::page_timers;

#[must_use]
pub fn window() -> Option<Window> {
    if cfg!(target_family = "wasm") {
        web_sys::window()
    } else {
        None
    }
}

#[must_use]
pub fn document() -> Option<Document> {
    window()?.document()
}

/// Milliseconds since the page was loaded.
#[must_use]
pub fn now() -> f64 {
    window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

/// Width and height of the window.
#[must_use]
pub fn window_size() -> (f64, f64) {
    let size = |value: Result<JsValue, JsValue>| {
        value
            .ok()
            .and_then(|value| value.as_f64())
            .unwrap_or_default()
    };
    window().map_or((0.0, 0.0), |window| {
        (size(window.inner_width()), size(window.inner_height()))
    })
}

/// The element that has the keyboard.
#[must_use]
pub fn focused() -> Option<WebElement> {
    document()?.active_element()
}

/// Gives the keyboard to an element. The page tells its focus listeners before this returns, so hold no
/// signal and no cell while you call it.
pub fn focus(element: &WebElement) {
    if let Some(element) = element.dyn_ref::<HtmlElement>() {
        // Fails only for an element that is not in a page.
        let _ = element.focus();
    }
}

/// WebKit knows `user-select` without its prefix only from Safari 27.3 on. Chromium takes the two as one.
const USER_SELECT: [&str; 2] = ["user-select", "-webkit-user-select"];

/// Says in the style of the whole page whether its text can be selected: `none`, or nothing to take that away.
pub fn set_body_user_select(value: &str) {
    let Some(body) = document().and_then(|document| document.body()) else {
        return;
    };
    for name in USER_SELECT {
        // Fails only for a style that cannot be written, such as a computed one.
        let _ = body.style().set_property(name, value);
    }
}

/// Whether the style of the page keeps its text from being selected, as it does while something is dragged.
#[must_use]
pub fn is_body_unselectable() -> bool {
    let Some(body) = document().and_then(|document| document.body()) else {
        return false;
    };
    let is_none = |name| body.style().get_property_value(name).as_deref() == Ok("none");
    USER_SELECT.into_iter().any(is_none)
}

/// Runs `call` in the component that is drawn or handled now, whenever the browser asks for it.
pub fn here<Input: 'static>(mut call: impl FnMut(Input) + 'static) -> impl FnMut(Input) + 'static {
    // Between two drawings there is a runtime and no component. The root stands in for one.
    let place = Runtime::try_current().map(|runtime| {
        let scope = runtime.try_current_scope_id().unwrap_or(ScopeId::ROOT);
        (Rc::downgrade(&runtime), scope)
    });
    move |input| match &place {
        Some((runtime, scope)) => {
            if let Some(runtime) = runtime.upgrade() {
                runtime.in_scope(*scope, || call(input));
            }
        }
        None => call(input),
    }
}

/// Listens until it is dropped. A handler may drop its own listener.
pub struct Listener {
    target: EventTarget,
    name: &'static str,
    is_capture: bool,
    handler: Closure<dyn FnMut(web_sys::Event)>,
}

impl Listener {
    fn new(
        target: &EventTarget,
        name: &'static str,
        is_capture: bool,
        call: impl FnMut(web_sys::Event) + 'static,
    ) -> Self {
        let handler = Closure::<dyn FnMut(web_sys::Event)>::new(here(call));
        let options = AddEventListenerOptions::new();
        options.set_capture(is_capture);
        // Chromium takes a wheel or a touch listener on the window as passive unless it is told.
        options.set_passive(false);
        // Fails only for a handler that is not a function.
        let _ = target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            handler.as_ref().unchecked_ref(),
            &options,
        );
        Self {
            target: target.clone(),
            name,
            is_capture,
            handler,
        }
    }

    /// Before any element hears it: `addEventListener(name, call, true)`.
    pub fn capture(
        target: &EventTarget,
        name: &'static str,
        call: impl FnMut(web_sys::Event) + 'static,
    ) -> Self {
        Self::new(target, name, true, call)
    }

    /// `addEventListener(name, call)`.
    pub fn bubble(
        target: &EventTarget,
        name: &'static str,
        call: impl FnMut(web_sys::Event) + 'static,
    ) -> Self {
        Self::new(target, name, false, call)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.name,
            self.handler.as_ref().unchecked_ref(),
            self.is_capture,
        );
    }
}

/// Calls back once, unless it is dropped first.
#[must_use = "it is called off when it is dropped"]
pub struct Timeout {
    id: f64,
    _call: Closure<dyn FnMut()>,
}

impl Timeout {
    pub fn new(milliseconds: i32, call: impl FnOnce() + 'static) -> Option<Self> {
        window()?;
        let mut call = Some(call);
        let mut call = here(move |()| {
            if let Some(call) = call.take() {
                call();
            }
        });
        let call = Closure::<dyn FnMut()>::new(move || call(()));
        let id = page_timers::set_timeout(call.as_ref().unchecked_ref(), milliseconds);
        Some(Self { id, _call: call })
    }

    /// The browser's number for it, its lowest 32 bits.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is a whole number, and the lowest bits tell the timers of a page apart"
    )]
    pub fn id(&self) -> u32 {
        self.id as u64 as u32
    }
}

impl Drop for Timeout {
    fn drop(&mut self) {
        if window().is_some() {
            page_timers::clear_timeout(self.id);
        }
    }
}

/// Calls back before the next frame, unless it is dropped first.
#[must_use = "it is called off when it is dropped"]
pub struct Frame {
    id: f64,
    _call: Closure<dyn FnMut()>,
}

impl Frame {
    pub fn new(call: impl FnOnce() + 'static) -> Option<Self> {
        window()?;
        let mut call = Some(call);
        let mut call = here(move |()| {
            if let Some(call) = call.take() {
                call();
            }
        });
        let call = Closure::<dyn FnMut()>::new(move || call(()));
        let id = page_timers::request_animation_frame(call.as_ref().unchecked_ref());
        Some(Self { id, _call: call })
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if window().is_some() {
            page_timers::cancel_animation_frame(self.id);
        }
    }
}

/// Calls back before the next frame. [`Frame`] is the one that can be called off.
pub fn next_frame(call: impl FnOnce() + 'static) {
    if let Some(window) = window() {
        let call = Closure::once_into_js(call);
        // Fails only for a page that is not shown any more.
        let _ = window.request_animation_frame(call.unchecked_ref());
    }
}

/// An element and the height it has now, with its padding and its border.
pub struct Resized {
    pub element: WebElement,
    pub height: f64,
}

/// Calls back when an element it watches changes size, and once right after it starts to watch one.
#[must_use = "it stops watching when it is dropped"]
pub struct SizeWatch {
    observer: ResizeObserver,
    _call: Closure<dyn FnMut(js_sys::Array)>,
}

impl SizeWatch {
    pub fn new(mut call: impl FnMut() + 'static) -> Option<Self> {
        Self::of_each(move |_| call())
    }

    /// [`new`](Self::new) for a `call` that asks which elements changed.
    pub fn of_each(mut call: impl FnMut(Vec<Resized>) + 'static) -> Option<Self> {
        window()?;
        let call = here(move |entries: js_sys::Array| {
            let resized = |entry: JsValue| {
                let entry: ResizeObserverEntry = entry.dyn_into().ok()?;
                let size: ResizeObserverSize = entry.border_box_size().get(0).dyn_into().ok()?;
                Some(Resized {
                    element: entry.target(),
                    height: size.block_size(),
                })
            };
            call(entries.iter().filter_map(resized).collect());
        });
        let call = Closure::<dyn FnMut(js_sys::Array)>::new(call);
        let observer = ResizeObserver::new(call.as_ref().unchecked_ref()).ok()?;
        Some(Self {
            observer,
            _call: call,
        })
    }

    pub fn watch(&self, element: &WebElement) {
        self.observer.observe(element);
    }
}

impl Drop for SizeWatch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// Calls back when an element it watches comes into view or leaves it, and once right after it starts to watch one. What a
/// box around the element cuts off is out of view too.
#[must_use = "it stops watching when it is dropped"]
pub struct SeenWatch {
    observer: IntersectionObserver,
    _call: Closure<dyn FnMut(js_sys::Array)>,
}

impl SeenWatch {
    pub fn new(mut call: impl FnMut(bool) + 'static) -> Option<Self> {
        window()?;
        let call = here(move |entries: js_sys::Array| {
            // An element that came and went between two frames has more entries than one.
            let newest = entries.pop().dyn_into::<IntersectionObserverEntry>();
            if let Ok(newest) = newest {
                call(newest.is_intersecting());
            }
        });
        let call = Closure::<dyn FnMut(js_sys::Array)>::new(call);
        let observer = IntersectionObserver::new(call.as_ref().unchecked_ref()).ok()?;
        Some(Self {
            observer,
            _call: call,
        })
    }

    pub fn watch(&self, element: &WebElement) {
        self.observer.observe(element);
    }
}

impl Drop for SeenWatch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// An element a component keeps to measure or focus: React's `useRef`. It is empty until the element is
/// in the page.
#[derive(Clone, Default)]
pub struct ElementRef(Rc<Cell<Option<WebElement>>>);

impl PartialEq for ElementRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl ElementRef {
    #[must_use]
    pub fn get(&self) -> Option<WebElement> {
        let element = self.0.take();
        self.0.set(element.clone());
        element
    }

    pub fn set(&self, element: Option<WebElement>) {
        self.0.set(element);
    }

    /// For `onmounted`.
    pub fn keep(&self, event: &MountedEvent) {
        if let Some(element) = mounted(event) {
            self.0.set(Some(element));
        }
    }

    /// For `onmounted` of a text area. Its caret starts at the start, where React leaves it. Dioxus sets the
    /// value after it made the element, which puts the caret at the end.
    pub fn keep_text_area(&self, event: &MountedEvent) {
        self.keep(event);
        let area = self
            .get()
            .filter(|element| focused().as_ref() != Some(element));
        if let Some(area) = area.and_then(|area| area.dyn_into::<HtmlTextAreaElement>().ok()) {
            // Fails for an input with no text to select, which this is not.
            let _ = area.set_selection_range(0, 0);
        }
    }

    /// Whether a node is in the element.
    #[must_use]
    pub fn contains(&self, node: Option<&web_sys::Node>) -> bool {
        node.is_some() && self.get().is_some_and(|element| element.contains(node))
    }
}

/// [`ElementRef`] for one component.
pub fn use_element_ref() -> ElementRef {
    use_hook(ElementRef::default)
}

/// The element an `onmounted` is about.
#[must_use]
pub fn mounted(event: &MountedEvent) -> Option<WebElement> {
    event.downcast::<WebElement>().cloned()
}

/// Listens on the document before any element does, for as long as `active`.
pub fn use_document_capture(
    active: bool,
    name: &'static str,
    call: impl FnMut(web_sys::Event) + 'static,
) {
    use_document_listener(active, name, true, call);
}

/// Listens on the document after every element, for as long as `active`.
pub fn use_document_bubble(
    active: bool,
    name: &'static str,
    call: impl FnMut(web_sys::Event) + 'static,
) {
    use_document_listener(active, name, false, call);
}

fn use_document_listener(
    active: bool,
    name: &'static str,
    is_capture: bool,
    call: impl FnMut(web_sys::Event) + 'static,
) {
    let call = use_callback(call);
    let listener = use_hook(|| Rc::new(RefCell::new(None::<Listener>)));
    use_effect(use_reactive!(|active| {
        let document = document().filter(|_| active);
        *listener.borrow_mut() = document.map(|document| {
            Listener::new(&document, name, is_capture, move |event| call.call(event))
        });
    }));
}

/// React's `onSelect` of a text field: calls `changed` when the field has the keyboard and its caret or its
/// selection is somewhere else than last time. The browser's own `select` tells only of a new selection.
pub fn use_selection_change(field: &ElementRef, mut changed: impl FnMut() + 'static) {
    let mut is_pressed = use_hook(|| CopyValue::new(false));
    let mut last = use_hook(|| CopyValue::new(None::<(Option<u32>, Option<u32>)>));
    let mut check = {
        let field = field.clone();
        move || {
            let field = field
                .get()
                .filter(|field| focused().as_ref() == Some(field) && !is_pressed());
            let Some(field) = field.and_then(|field| field.dyn_into::<HtmlTextAreaElement>().ok())
            else {
                return;
            };
            let selection = (
                field.selection_start().ok().flatten(),
                field.selection_end().ok().flatten(),
            );
            if last() != Some(selection) {
                last.set(Some(selection));
                changed();
            }
        }
    };
    let check = use_callback(move |()| check());
    use_document_capture(true, "focusin", move |_| last.set(None));
    use_document_capture(true, "mousedown", move |_| is_pressed.set(true));
    for name in ["contextmenu", "mouseup", "dragend"] {
        use_document_capture(true, name, move |_| {
            is_pressed.set(false);
            check.call(());
        });
    }
    for name in ["keydown", "keyup"] {
        use_document_capture(true, name, move |_| check.call(()));
    }
    // A browser tells the field itself of a selection in it, and React hears only what the document is told.
    use_document_capture(true, "selectionchange", move |event| {
        if event.target() == event.current_target() {
            check.call(());
        }
    });
}

/// Calls `close` for a press outside all of these elements. A menu that was moved to the end of the page
/// is outside its button, so name both.
pub fn use_outside_press<const COUNT: usize>(
    active: bool,
    inside: [&ElementRef; COUNT],
    mut close: impl FnMut() + 'static,
) {
    let inside = inside.map(Clone::clone);
    use_document_capture(active, "mousedown", move |event| {
        let target = target_node(&event);
        if !inside
            .iter()
            .any(|element| element.contains(target.as_ref()))
        {
            close();
        }
    });
}

/// Calls `close` for Escape, before a dialog under the menu hears it.
pub fn use_escape(active: bool, mut close: impl FnMut(&web_sys::Event) + 'static) {
    use_document_capture(active, "keydown", move |event| {
        if is_key(&event, "Escape") {
            close(&event);
        }
    });
}

/// Whether it is this key, by its name in `KeyboardEvent.key`.
#[must_use]
pub fn is_key(event: &web_sys::Event, name: &str) -> bool {
    let event = event.dyn_ref::<web_sys::KeyboardEvent>();
    event.is_some_and(|event| event.key() == name)
}

/// Runs `call` once the page has what is being drawn now, and before the effects of what is new in it. As in
/// React, where every cleanup of a drawing comes before its first effect.
pub fn after_this(call: impl FnOnce() + 'static) {
    if window().is_some() {
        spawn_forever(async move { call() });
    }
}

/// Loads the page again: `window.location.reload()`.
pub fn reload() {
    if let Some(window) = window() {
        // Fails only for a page that may not leave its address.
        let _ = window.location().reload();
    }
}

/// The elements in `element` that match, in the order of the page.
#[must_use]
pub fn all_in(element: &WebElement, selector: &str) -> Vec<WebElement> {
    let found = element.query_selector_all(selector).into_iter();
    let nodes =
        found.flat_map(|found| (0..found.length()).filter_map(move |index| found.get(index)));
    nodes.filter_map(|node| node.dyn_into().ok()).collect()
}

/// `scrollTop` or `scrollLeft` with its fraction, which `web_sys` drops.
#[must_use]
pub fn scroll_offset(element: &WebElement, name: &str) -> f64 {
    let offset = js_sys::Reflect::get(element, &name.into()).ok();
    offset
        .and_then(|offset| offset.as_f64())
        .unwrap_or_default()
}

/// Scrolls one element to where the other is.
pub fn scroll_like(element: &WebElement, other: &WebElement) {
    for name in ["scrollTop", "scrollLeft"] {
        // Fails only on a frozen object, which an element is not.
        let _ = js_sys::Reflect::set(element, &name.into(), &scroll_offset(other, name).into());
    }
}

/// Scrolls what is around the element just far enough to show it.
pub fn scroll_to_nearest(element: &WebElement) {
    let options = web_sys::ScrollIntoViewOptions::new();
    options.set_block(web_sys::ScrollLogicalPosition::Nearest);
    options.set_inline(web_sys::ScrollLogicalPosition::Nearest);
    element.scroll_into_view_with_scroll_into_view_options(&options);
}

/// Starts each animation of the element at the page's time zero, so it is in step with every other.
pub fn start_animations_together(element: &WebElement) {
    let element = JsValue::from(element);
    let ask = js_sys::Reflect::get(&element, &"getAnimations".into()).ok();
    let list = ask.and_then(|ask| ask.dyn_ref::<js_sys::Function>()?.call0(&element).ok());
    let start_time = JsValue::from("startTime");
    for animation in list
        .iter()
        .flat_map(|list| js_sys::Array::from(list).to_vec())
    {
        let started = js_sys::Reflect::get(&animation, &start_time).ok();
        if started.and_then(|started| started.as_f64()) != Some(0.0) {
            // Fails only on a frozen object, which an animation is not.
            let _ = js_sys::Reflect::set(&animation, &start_time, &JsValue::from(0));
        }
    }
}

/// The browser's own event behind one of Dioxus.
pub trait WebEvent {
    fn web(&self) -> Option<web_sys::Event>;
}

macro_rules! web_event {
    ($($data:ty => $web:ty),* $(,)?) => {$(
        impl WebEvent for Event<$data> {
            fn web(&self) -> Option<web_sys::Event> {
                self.data().downcast::<$web>().map(|event| event.clone().into())
            }
        }
    )*};
}

web_event! {
    AnimationData => web_sys::AnimationEvent,
    ClipboardData => web_sys::Event,
    DragData => web_sys::DragEvent,
    FocusData => web_sys::FocusEvent,
    FormData => web_sys::Event,
    KeyboardData => web_sys::KeyboardEvent,
    MouseData => web_sys::MouseEvent,
    PointerData => web_sys::PointerEvent,
    WheelData => web_sys::WheelEvent,
}

/// React's `event.stopPropagation()`: no element above hears the event, and no listener on the document or
/// the window that is not in the capture phase. Dioxus' own reaches only the elements.
pub fn stop<Data: ?Sized + 'static>(event: &Event<Data>)
where
    Event<Data>: WebEvent,
{
    event.stop_propagation();
    if let Some(event) = event.web() {
        event.stop_propagation();
    }
}

/// React's `event.defaultPrevented`: whether a handler here or one of the page's own said no.
#[must_use]
pub fn is_prevented<Data: ?Sized + 'static>(event: &Event<Data>) -> bool
where
    Event<Data>: WebEvent,
{
    !event.default_action_enabled() || event.web().is_some_and(|event| event.default_prevented())
}

/// Whether the event came from the element that listens, or from something in it.
#[must_use]
pub fn is_within(event: &web_sys::Event, element: &WebElement) -> bool {
    target_node(event).is_some_and(|target| element.contains(Some(&target)))
}

#[must_use]
pub fn target_node(event: &web_sys::Event) -> Option<web_sys::Node> {
    event.target().and_then(|target| target.dyn_into().ok())
}
