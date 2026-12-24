//! The page the app really runs in, behind the traits its logic takes. Nothing here decides anything.

use futures_util::future::{LocalBoxFuture, ready};
use js_sys::{Function, JSON, Promise, Reflect};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_helpers_board::page::{
    Clock, Element, GuestView, Page, Rect, Spawn, StyledElement, ViewportSize,
};
use kangentic_ui_helpers_text::page::IdleCallbacks;
use kangentic_ui_hooks::window::WindowFocus;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::Screens;
use serde_json::Value;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Event, EventInit, HtmlDocument, HtmlElement, HtmlInputElement, KeyboardEvent, KeyboardEventInit,
};

/// An element of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserElement(pub web_sys::Element);

impl BrowserElement {
    fn html(&self) -> Option<&HtmlElement> {
        self.0.dyn_ref()
    }

    fn property(&self, name: &str) -> JsValue {
        // Fails only for what is no object.
        Reflect::get(&self.0, &name.into()).unwrap_or(JsValue::UNDEFINED)
    }

    /// Any kind of field, for what every kind has.
    fn field(&self) -> &HtmlInputElement {
        self.0.unchecked_ref()
    }

    fn place(&self, name: &str) -> Option<usize> {
        let place = self.property(name).as_f64()?;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the page counts characters"
        )]
        let place = place as usize;
        Some(place)
    }

    fn method(&self, name: &str) -> Option<Function> {
        self.property(name).dyn_into().ok()
    }

    fn dispatch(&self, event: Result<Event, JsValue>) {
        if let Ok(event) = event {
            // Fails only for an event that is being sent already.
            let _ = self.0.dispatch_event(&event);
        }
    }
}

fn one(found: Result<Option<web_sys::Element>, JsValue>) -> Option<BrowserElement> {
    found.ok().flatten().map(BrowserElement)
}

/// The number in front of a length such as `12.5px`.
pub(crate) fn pixels(style: &str) -> f64 {
    style.trim_end_matches("px").parse().unwrap_or(f64::NAN)
}

/// A computed style of an element.
pub(crate) fn computed(element: &web_sys::Element, name: &str) -> String {
    let style = page::window().and_then(|window| window.get_computed_style(element).ok().flatten());
    let value = style.and_then(|style| style.get_property_value(name).ok());
    value.unwrap_or_default()
}

impl Element for BrowserElement {
    fn tag_name(&self) -> String {
        self.0.tag_name()
    }

    fn is_html(&self) -> bool {
        self.html().is_some()
    }

    fn is_connected(&self) -> bool {
        self.0.is_connected()
    }

    fn rect(&self) -> Rect {
        let rect = self.0.get_bounding_client_rect();
        Rect::new(rect.left(), rect.top(), rect.width(), rect.height())
    }

    fn client_width(&self) -> f64 {
        self.0.client_width().into()
    }

    fn offset_width(&self) -> f64 {
        self.html().map_or(0.0, |element| element.offset_width().into())
    }

    fn parent(&self) -> Option<Self> {
        self.0.parent_element().map(Self)
    }

    fn has_class(&self, class: &str) -> bool {
        self.0.class_list().contains(class)
    }

    fn matches(&self, selector: &str) -> bool {
        self.0.matches(selector).unwrap_or_default()
    }

    fn closest(&self, selector: &str) -> Option<Self> {
        one(self.0.closest(selector))
    }

    fn contains(&self, other: &Self) -> bool {
        self.0.contains(Some(&other.0))
    }

    fn query(&self, selector: &str) -> Option<Self> {
        one(self.0.query_selector(selector))
    }

    fn count(&self, selector: &str) -> usize {
        page::all_in(&self.0, selector).len()
    }

    fn focus(&self) {
        page::focus(&self.0);
    }

    fn input_type(&self) -> String {
        self.property("type").as_string().unwrap_or_default()
    }

    fn is_disabled(&self) -> bool {
        self.property("disabled").is_truthy()
    }

    fn is_read_only(&self) -> bool {
        self.property("readOnly").is_truthy()
    }

    fn is_content_editable(&self) -> bool {
        self.html().is_some_and(HtmlElement::is_content_editable)
    }

    fn value(&self) -> String {
        self.property("value").as_string().unwrap_or_default()
    }

    fn set_value(&self, value: &str) {
        self.field().set_value(value);
    }

    fn selection(&self) -> Option<(usize, usize)> {
        Some((self.place("selectionStart")?, self.place("selectionEnd")?))
    }

    fn set_cursor(&self, place: usize) {
        let place = u32::try_from(place).unwrap_or(u32::MAX);
        // A type with no selection refuses, and keeps its cursor.
        let _ = self.field().set_selection_range(place, place);
    }

    fn dispatch_input(&self) {
        let init = EventInit::new();
        init.set_bubbles(true);
        self.dispatch(Event::new_with_event_init_dict("input", &init));
    }

    fn dispatch_enter(&self) {
        let init = KeyboardEventInit::new();
        init.set_key("Enter");
        init.set_code("Enter");
        init.set_bubbles(true);
        init.set_cancelable(true);
        let event = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init);
        self.dispatch(event.map(Into::into));
    }
}

impl StyledElement for BrowserElement {
    fn attribute(&self, name: &str) -> Option<String> {
        self.0.get_attribute(name)
    }

    fn set_attribute(&self, name: &str, value: &str) {
        // Fails only for a name that is none.
        let _ = self.0.set_attribute(name, value);
    }

    fn remove_attribute(&self, name: &str) {
        let _ = self.0.remove_attribute(name);
    }

    fn style(&self, name: &str) -> String {
        let value = self
            .html()
            .map(|element| element.style().get_property_value(name));
        value.and_then(Result::ok).unwrap_or_default()
    }

    fn set_style(&self, name: &str, value: &str) {
        if let Some(element) = self.html() {
            // The page leaves out a value it cannot read, and does not fail.
            let _ = element.style().set_property(name, value);
        }
    }

    fn remove_style(&self, name: &str) {
        if let Some(element) = self.html() {
            let _ = element.style().remove_property(name);
        }
    }

    fn remove_class(&self, class: &str) {
        // Fails only for a class with a space in it.
        let _ = self.0.class_list().remove_1(class);
    }

    fn query_all(&self, selector: &str) -> Vec<Self> {
        page::all_in(&self.0, selector).into_iter().map(Self).collect()
    }

    fn deep_copy(&self) -> Self {
        let copy = self.0.clone_node_with_deep(true).ok();
        // The copy of an element is an element.
        let copy = copy.and_then(|copy| copy.dyn_into().ok());
        copy.map_or_else(|| self.clone(), Self)
    }

    fn replace_children(&self, children: &[Self]) {
        self.0.set_text_content(None);
        for child in children {
            // Fails only for an element that would then be in itself.
            let _ = self.0.append_child(&child.0);
        }
    }

    fn offset_top(&self) -> f64 {
        self.html().map_or(0.0, |element| element.offset_top().into())
    }

    fn offset_height(&self) -> f64 {
        self.html().map_or(0.0, |element| element.offset_height().into())
    }

    fn padding_top(&self) -> f64 {
        let padding = pixels(&computed(&self.0, "padding-top"));
        if padding.is_nan() { 0.0 } else { padding }
    }
}

/// `String(value)`
fn text_of(value: &JsValue) -> String {
    let text = Reflect::get(&js_sys::global(), &"String".into()).and_then(JsValue::dyn_into::<Function>);
    let text = text.and_then(|text| text.call1(&JsValue::UNDEFINED, value));
    text.ok().and_then(|text| text.as_string()).unwrap_or_default()
}

/// What JavaScript threw.
pub(crate) fn thrown(thrown: &JsValue) -> CaughtError {
    let Some(error) = thrown.dyn_ref::<js_sys::Error>() else {
        return CaughtError {
            message: text_of(thrown),
            ..CaughtError::default()
        };
    };
    CaughtError {
        name: Some(error.name().into()),
        message: error.message().into(),
        ..CaughtError::default()
    }
}

fn read_json(answer: &JsValue) -> Value {
    let text = JSON::stringify(answer).ok().and_then(|text| text.as_string());
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// A Browser pane is its element with the two methods of Electron's `<webview>`. Whoever draws the pane puts them
/// there. An element without them is a guest that is not ready.
impl GuestView for BrowserElement {
    fn run_script(&self, script: &str) -> LocalBoxFuture<'static, Result<Value, CaughtError>> {
        let not_ready = || CaughtError {
            name: Some("Error".to_owned()),
            message:
                "The WebView must be attached to the DOM and the dom-ready event emitted before this method \
                      can be called."
                    .to_owned(),
            ..CaughtError::default()
        };
        let started = self
            .method("executeJavaScript")
            .ok_or_else(not_ready)
            .and_then(|run| run.call1(&self.0, &script.into()).map_err(|error| thrown(&error)));
        match started {
            Ok(started) => Box::pin(async move {
                let answer = JsFuture::from(Promise::resolve(&started)).await;
                answer
                    .map(|answer| read_json(&answer))
                    .map_err(|error| thrown(&error))
            }),
            Err(error) => Box::pin(ready(Err(error))),
        }
    }

    fn zoom_factor(&self) -> Option<f64> {
        self.method("getZoomFactor")?.call0(&self.0).ok()?.as_f64()
    }
}

/// The document and its window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BrowserPage;

impl BrowserPage {
    fn html() -> Option<HtmlDocument> {
        page::document()?.dyn_into().ok()
    }

    fn selection() -> Option<web_sys::Selection> {
        page::window()?.get_selection().ok().flatten()
    }
}

impl Page for BrowserPage {
    type Element = BrowserElement;

    fn active_element(&self) -> Option<BrowserElement> {
        page::focused().map(BrowserElement)
    }

    fn is_body(&self, element: &BrowserElement) -> bool {
        let body = page::document().and_then(|document| document.body());
        body.is_some_and(|body| *AsRef::<web_sys::Element>::as_ref(&body) == element.0)
    }

    fn contains(&self, element: &BrowserElement) -> bool {
        page::document().is_some_and(|document| document.contains(Some(&element.0)))
    }

    fn query(&self, selector: &str) -> Option<BrowserElement> {
        one(page::document()?.query_selector(selector))
    }

    fn query_all(&self, selector: &str) -> Vec<BrowserElement> {
        let root = page::document().and_then(|document| document.document_element());
        // The root itself is no match of an `all_in`, and nobody looks for it here.
        root.map_or_else(Vec::new, |root| BrowserElement(root).query_all(selector))
    }

    fn escape_selector(&self, text: &str) -> String {
        web_sys::css::escape(text)
    }

    fn element_from_point(&self, x: f64, y: f64) -> Option<BrowserElement> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the bindings take a place in a window as this"
        )]
        let found = page::document()?.element_from_point(x as f32, y as f32);
        found.map(BrowserElement)
    }

    fn viewport(&self) -> ViewportSize {
        let (width, height) = page::window_size();
        ViewportSize { width, height }
    }

    fn has_selection(&self) -> bool {
        Self::selection().is_some()
    }

    fn extend_selection_backward(&self) {
        if let Some(selection) = Self::selection() {
            // Fails only for words the page does not know.
            let _ = selection.modify("extend", "backward", "character");
        }
    }

    fn delete_selection(&self) {
        if let Some(document) = Self::html() {
            // Where nothing can be edited, nothing is deleted.
            let _ = document.exec_command("delete");
        }
    }

    fn insert_text(&self, text: &str) -> bool {
        let typed = Self::html()
            .map(|document| document.exec_command_with_show_ui_and_value("insertText", false, text));
        typed.and_then(Result::ok).unwrap_or_default()
    }
}

impl Clock for BrowserPage {
    fn now(&self) -> i64 {
        if page::window().is_none() {
            return 0;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole milliseconds, far below 2^53"
        )]
        let now = js_sys::Date::now() as i64;
        now
    }
}

impl WindowFocus for BrowserPage {
    fn on_blur(&self, run: Box<dyn Fn()>) -> Subscription {
        on_window("blur", run)
    }

    fn on_focus(&self, run: Box<dyn Fn()>) -> Subscription {
        on_window("focus", run)
    }
}

/// Listens on the window until what comes back is dropped.
pub(crate) fn on_window(name: &'static str, run: Box<dyn Fn()>) -> Subscription {
    let listener = page::window().map(|window| Listener::bubble(&window, name, move |_| run()));
    Subscription::new(move || drop(listener))
}

/// The window's idle time. An engine without `requestIdleCallback` has none of these.
#[derive(Debug, Clone, Copy)]
pub struct BrowserIdle(());

impl BrowserIdle {
    #[must_use]
    pub fn of_page() -> Option<Self> {
        let window = page::window()?;
        let ask = Reflect::get(&window, &"requestIdleCallback".into()).ok()?;
        ask.is_function().then_some(Self(()))
    }
}

impl IdleCallbacks for BrowserIdle {
    fn request_idle_callback(&self, run: Box<dyn FnOnce()>) {
        if let Some(window) = page::window() {
            // Fails only for a page that is not shown any more.
            let _ = window.request_idle_callback(Closure::once_into_js(run).unchecked_ref());
        }
    }
}

/// Runs work where the screens run, to its end.
#[derive(Clone)]
pub struct ScreenWork(pub Screens);

impl Spawn for ScreenWork {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.spawn(work);
    }
}

/// Runs work with no screen around it. Such work shows nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct PageWork;

impl Spawn for PageWork {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        wasm_bindgen_futures::spawn_local(work);
    }
}

/// Whether the user wants no motion: the app's own setting, or the computer's.
pub(crate) fn motion_reduced() -> bool {
    use kangentic_ui_helpers_text::motion_reduced::{NO_MOTION_CLASS, motion_reduced};
    let root = page::document().and_then(|document| document.document_element());
    motion_reduced(
        root.is_some_and(|root| root.class_list().contains(NO_MOTION_CLASS)),
        || {
            let query = page::window().and_then(|window| {
                window
                    .match_media("(prefers-reduced-motion: reduce)")
                    .ok()
                    .flatten()
            });
            query.is_some_and(|query| query.matches())
        },
    )
}
