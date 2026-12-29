//! The browser's document behind the page traits of the helper crates. No decisions in here.
//!
//! The drag of the board needs it first. It is whole, so dictation and the focus guards can take the same one.

use std::rc::Rc;

use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::use_board_drag_drop::ClassedElement;
use kangentic_ui_hooks::window::WindowFocus;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::page::{Element, Page, Rect, StyledElement, ViewportSize};
use kangentic_ui_utils_text::page::{Frames, Microtasks};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    CssStyleDeclaration, Event, EventInit, HtmlElement, KeyboardEvent, KeyboardEventInit, Node,
};

#[wasm_bindgen]
extern "C" {
    /// What only a text field has.
    type Field;
    #[wasm_bindgen(method, getter, js_name = type)]
    fn kind(this: &Field) -> Option<String>;
    #[wasm_bindgen(method, getter)]
    fn disabled(this: &Field) -> Option<bool>;
    #[wasm_bindgen(method, getter, js_name = readOnly)]
    fn read_only(this: &Field) -> Option<bool>;
    #[wasm_bindgen(method, getter)]
    fn value(this: &Field) -> Option<String>;
    #[wasm_bindgen(method, setter)]
    fn set_value(this: &Field, value: &str);
    #[wasm_bindgen(method, getter, js_name = selectionStart)]
    fn selection_start(this: &Field) -> Option<u32>;
    #[wasm_bindgen(method, getter, js_name = selectionEnd)]
    fn selection_end(this: &Field) -> Option<u32>;
    #[wasm_bindgen(method, catch, js_name = setSelectionRange)]
    fn set_selection_range(this: &Field, start: u32, end: u32) -> Result<(), JsValue>;

    /// `web-sys` has `execCommand` only behind a build flag.
    type Editing;
    #[wasm_bindgen(method, catch, js_name = execCommand)]
    fn exec_command(
        this: &Editing,
        name: &str,
        shows_ui: bool,
        value: &str,
    ) -> Result<bool, JsValue>;

    type Selected;
    #[wasm_bindgen(method, catch)]
    fn modify(this: &Selected, alter: &str, direction: &str, by: &str) -> Result<(), JsValue>;

    #[wasm_bindgen(js_namespace = CSS, js_name = escape)]
    fn escape_css(text: &str) -> String;
}

/// `CSS.escape`: makes text safe between the quotes of a selector.
#[must_use]
pub fn escape_selector(text: &str) -> String {
    if page::window().is_some() {
        escape_css(text)
    } else {
        text.to_owned()
    }
}

/// One element of the browser's page.
#[derive(Clone, PartialEq)]
pub struct BrowserElement(pub web_sys::Element);

impl BrowserElement {
    fn own_style(&self) -> Option<CssStyleDeclaration> {
        self.0.dyn_ref::<HtmlElement>().map(HtmlElement::style)
    }

    fn field(&self) -> &Field {
        self.0.unchecked_ref()
    }

    fn found(found: Result<Option<web_sys::Element>, JsValue>) -> Option<Self> {
        found.ok().flatten().map(Self)
    }
}

impl Element for BrowserElement {
    fn tag_name(&self) -> String {
        self.0.tag_name()
    }

    fn is_html(&self) -> bool {
        self.0.is_instance_of::<HtmlElement>()
    }

    fn is_connected(&self) -> bool {
        self.0.is_connected()
    }

    fn rect(&self) -> Rect {
        let rect = self.0.get_bounding_client_rect();
        Rect::new(rect.left(), rect.top(), rect.width(), rect.height())
    }

    fn client_width(&self) -> f64 {
        f64::from(self.0.client_width())
    }

    fn offset_width(&self) -> f64 {
        let element = self.0.dyn_ref::<HtmlElement>();
        element.map_or(0.0, |element| f64::from(element.offset_width()))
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
        Self::found(self.0.closest(selector))
    }

    fn contains(&self, other: &Self) -> bool {
        self.0.contains(Some(&other.0))
    }

    fn query(&self, selector: &str) -> Option<Self> {
        Self::found(self.0.query_selector(selector))
    }

    fn count(&self, selector: &str) -> usize {
        page::all_in(&self.0, selector).len()
    }

    fn focus(&self) {
        page::focus(&self.0);
    }

    fn input_type(&self) -> String {
        self.field().kind().unwrap_or_default()
    }

    fn is_disabled(&self) -> bool {
        self.field().disabled().unwrap_or_default()
    }

    fn is_read_only(&self) -> bool {
        self.field().read_only().unwrap_or_default()
    }

    fn is_content_editable(&self) -> bool {
        let element = self.0.dyn_ref::<HtmlElement>();
        element.is_some_and(HtmlElement::is_content_editable)
    }

    fn value(&self) -> String {
        self.field().value().unwrap_or_default()
    }

    fn set_value(&self, value: &str) {
        self.field().set_value(value);
    }

    fn selection(&self) -> Option<(usize, usize)> {
        let (start, end) = (
            self.field().selection_start()?,
            self.field().selection_end()?,
        );
        Some((start as usize, end as usize))
    }

    fn set_cursor(&self, place: usize) {
        let place = u32::try_from(place).unwrap_or(u32::MAX);
        // Fails for a type of field that has no selection.
        let _ = self.field().set_selection_range(place, place);
    }

    fn dispatch_input(&self) {
        let bubbles = EventInit::new();
        bubbles.set_bubbles(true);
        if let Ok(event) = Event::new_with_event_init_dict("input", &bubbles) {
            // It fails only for an event that is being sent, and this one is new.
            let _ = self.0.dispatch_event(&event);
        }
    }

    fn dispatch_enter(&self) {
        let enter = KeyboardEventInit::new();
        enter.set_key("Enter");
        enter.set_code("Enter");
        enter.set_bubbles(true);
        enter.set_cancelable(true);
        if let Ok(event) = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &enter) {
            // It fails only for an event that is being sent, and this one is new.
            let _ = self.0.dispatch_event(&event);
        }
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
        let style = self.own_style();
        style
            .and_then(|style| style.get_property_value(name).ok())
            .unwrap_or_default()
    }

    fn set_style(&self, name: &str, value: &str) {
        if let Some(style) = self.own_style() {
            let _ = style.set_property(name, value);
        }
    }

    fn remove_style(&self, name: &str) {
        if let Some(style) = self.own_style() {
            let _ = style.remove_property(name);
        }
    }

    fn remove_class(&self, class: &str) {
        let _ = self.0.class_list().remove_1(class);
    }

    fn query_all(&self, selector: &str) -> Vec<Self> {
        page::all_in(&self.0, selector)
            .into_iter()
            .map(Self)
            .collect()
    }

    fn deep_copy(&self) -> Self {
        let copy = self.0.clone_node_with_deep(true).ok();
        let copy = copy.and_then(|copy| copy.dyn_into().ok());
        // A copy of an element is an element.
        copy.map_or_else(|| self.clone(), Self)
    }

    fn replace_children(&self, children: &[Self]) {
        self.0.set_text_content(None);
        for child in children {
            // It fails only for an element that would then be in itself.
            let _ = self.0.append_child(child.0.unchecked_ref::<Node>());
        }
    }

    fn offset_top(&self) -> f64 {
        let element = self.0.dyn_ref::<HtmlElement>();
        element.map_or(0.0, |element| f64::from(element.offset_top()))
    }

    fn offset_height(&self) -> f64 {
        let element = self.0.dyn_ref::<HtmlElement>();
        element.map_or(0.0, |element| f64::from(element.offset_height()))
    }

    fn padding_top(&self) -> f64 {
        let style =
            page::window().and_then(|window| window.get_computed_style(&self.0).ok().flatten());
        let padding = style.and_then(|style| style.get_property_value("padding-top").ok());
        let padding = padding.and_then(|padding| padding.trim_end_matches("px").parse().ok());
        padding.unwrap_or_default()
    }
}

impl ClassedElement for BrowserElement {
    fn add_class(&self, class: &str) {
        let _ = self.0.class_list().add_1(class);
    }
}

/// The document of the window.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserPage;

fn command(name: &str, value: &str) -> bool {
    page::document().is_some_and(|document| {
        let document = document.unchecked_ref::<Editing>();
        document
            .exec_command(name, false, value)
            .unwrap_or_default()
    })
}

fn selection() -> Option<web_sys::Selection> {
    page::window()?.get_selection().ok().flatten()
}

impl Page for BrowserPage {
    type Element = BrowserElement;

    fn active_element(&self) -> Option<BrowserElement> {
        page::focused().map(BrowserElement)
    }

    fn is_body(&self, element: &BrowserElement) -> bool {
        let body = page::document().and_then(|document| document.body());
        body.is_some_and(|body| *body == element.0)
    }

    fn contains(&self, element: &BrowserElement) -> bool {
        page::document().is_some_and(|document| document.contains(Some(&element.0)))
    }

    fn query(&self, selector: &str) -> Option<BrowserElement> {
        BrowserElement::found(page::document()?.query_selector(selector))
    }

    fn query_all(&self, selector: &str) -> Vec<BrowserElement> {
        let root = page::document().and_then(|document| document.document_element());
        let found = root.map(|root| page::all_in(&root, selector));
        found
            .unwrap_or_default()
            .into_iter()
            .map(BrowserElement)
            .collect()
    }

    fn escape_selector(&self, text: &str) -> String {
        escape_selector(text)
    }

    fn element_from_point(&self, x: f64, y: f64) -> Option<BrowserElement> {
        #[expect(clippy::cast_possible_truncation, reason = "web-sys takes it as f32")]
        let (x, y) = (x as f32, y as f32);
        page::document()?
            .element_from_point(x, y)
            .map(BrowserElement)
    }

    fn viewport(&self) -> ViewportSize {
        let (width, height) = page::window_size();
        ViewportSize { width, height }
    }

    fn has_selection(&self) -> bool {
        selection().is_some()
    }

    fn extend_selection_backward(&self) {
        if let Some(selection) = selection() {
            let selection = selection.unchecked_ref::<Selected>();
            // It fails only for words that the browser does not know.
            let _ = selection.modify("extend", "backward", "character");
        }
    }

    fn delete_selection(&self) {
        command("delete", "");
    }

    fn insert_text(&self, text: &str) -> bool {
        command("insertText", text)
    }
}

/// The window's frames. What they run can change what the screens draw.
pub struct BrowserFrames(Screens);

impl BrowserFrames {
    /// Call it where the screens run.
    #[must_use]
    pub fn here() -> Self {
        Self(Screens::here())
    }
}

impl Frames for BrowserFrames {
    fn request_frame(&self, run: Box<dyn FnOnce(f64)>) {
        let screens = self.0.clone();
        if let Some(window) = page::window() {
            let run = Closure::once_into_js(move |time: f64| {
                let _screens = screens.enter();
                run(time);
            });
            // Fails only for a page that is not shown any more.
            let _ = window.request_animation_frame(run.unchecked_ref());
        }
    }
}

/// `queueMicrotask`
pub struct BrowserMicrotasks(Screens);

impl BrowserMicrotasks {
    /// Call it where the screens run.
    #[must_use]
    pub fn here() -> Self {
        Self(Screens::here())
    }
}

impl Microtasks for BrowserMicrotasks {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        let screens = self.0.clone();
        if let Some(window) = page::window() {
            let run = Closure::once_into_js(move || {
                let _screens = screens.enter();
                run();
            });
            window.queue_microtask(run.unchecked_ref());
        }
    }
}

/// Whether the person is in this window.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserFocus;

fn hear(name: &'static str, run: Box<dyn Fn()>) -> Subscription {
    // One can drop its own subscription while it runs.
    let run: Rc<dyn Fn()> = Rc::from(run);
    let listener = page::window().map(|window| {
        Listener::bubble(&window, name, move |_| {
            let run = Rc::clone(&run);
            run();
        })
    });
    Subscription::new(move || drop(listener))
}

impl WindowFocus for BrowserFocus {
    fn on_blur(&self, run: Box<dyn Fn()>) -> Subscription {
        hear("blur", run)
    }

    fn on_focus(&self, run: Box<dyn Fn()>) -> Subscription {
        hear("focus", run)
    }
}
