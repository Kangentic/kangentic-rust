//! What dragging asks of the page. No decisions in here.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    AddEventListenerOptions, CssStyleDeclaration, Document, Element, Event, EventTarget,
    FocusOptions, HtmlElement, Node, PointerEvent, ResizeObserver, ResizeObserverEntry,
    ScrollBehavior, ScrollIntoViewOptions, ScrollLogicalPosition, ScrollToOptions, Window,
};

use kangentic_page::page_timers;

use super::geometry::{Point, Rect};
use super::scrolling::Scroller;

#[wasm_bindgen]
extern "C" {
    /// `Element.animate`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, js_name = animate)]
    fn play(this: &Animated, keyframes: &JsValue, options: &JsValue) -> Playing;

    type Playing;
    #[wasm_bindgen(method, setter, js_name = onfinish)]
    fn set_on_finish(this: &Playing, call: &JsValue);

    /// `MutationObserver`, whose binding in `web-sys` this crate does not switch on.
    #[wasm_bindgen(js_name = MutationObserver)]
    type ChangeObserver;
    #[wasm_bindgen(constructor, js_class = "MutationObserver")]
    fn new(call: &js_sys::Function) -> ChangeObserver;
    #[wasm_bindgen(method)]
    fn observe(this: &ChangeObserver, target: &Node, options: &JsValue);
    #[wasm_bindgen(method)]
    fn disconnect(this: &ChangeObserver);

    type Change;
    #[wasm_bindgen(method, getter)]
    fn target(this: &Change) -> Node;

    /// A browser answers fractions here, on a scaled screen for one. `web-sys` cuts them off.
    type Fractions;
    #[wasm_bindgen(method, getter, js_name = clientX)]
    fn client_x(this: &Fractions) -> f64;
    #[wasm_bindgen(method, getter, js_name = clientY)]
    fn client_y(this: &Fractions) -> f64;
    #[wasm_bindgen(method, getter, js_name = scrollLeft)]
    fn scroll_left(this: &Fractions) -> f64;
    #[wasm_bindgen(method, getter, js_name = scrollTop)]
    fn scroll_top(this: &Fractions) -> f64;
}

/// What can take the keyboard, as `@dnd-kit/utilities` lists it.
const FOCUSABLE: &str = "a,frame,iframe,input:not([type=hidden]):not(:disabled),select:not(:disabled),textarea:not(:disabled),button:not(:disabled),*[tabindex]";

/// `None` in a test that draws natively, where asking the browser would panic.
pub(crate) fn window() -> Option<Window> {
    if cfg!(target_family = "wasm") {
        web_sys::window()
    } else {
        None
    }
}

pub(crate) fn document() -> Option<Document> {
    window()?.document()
}

fn computed(element: &Element) -> Option<CssStyleDeclaration> {
    window()?.get_computed_style(element).ok().flatten()
}

fn value(style: &CssStyleDeclaration, name: &str) -> String {
    style.get_property_value(name).unwrap_or_default()
}

pub(crate) fn style_of(element: &Element) -> Option<CssStyleDeclaration> {
    element.dyn_ref::<HtmlElement>().map(HtmlElement::style)
}

/// Writes one inline style, or takes it away.
pub(crate) fn set_style(element: &Element, name: &str, text: Option<&str>) {
    if let Some(style) = style_of(element) {
        // Fails only for a style sheet that is read-only, which an element's own is not.
        let _ = match text {
            Some(text) => style.set_property(name, text),
            None => style.remove_property(name).map(|_| ()),
        };
    }
}

/// Where the element is drawn now.
pub(crate) fn drawn_rect(element: &Element) -> Rect {
    let rect = element.get_bounding_client_rect();
    Rect {
        left: rect.left(),
        top: rect.top(),
        width: rect.width(),
        height: rect.height(),
    }
}

/// The element's transform as move and scale: `(x, y, scaleX, scaleY)`. `None` without one.
fn transform_of(style: &CssStyleDeclaration) -> Option<(f64, f64, f64, f64)> {
    let transform = value(style, "transform");
    let numbers = |text: &str| -> Vec<f64> {
        text.trim_end_matches(')')
            .split(", ")
            .map(|part| part.parse().unwrap_or_default())
            .collect()
    };
    if let Some(rest) = transform.strip_prefix("matrix3d(") {
        let part = numbers(rest);
        Some((
            *part.get(12)?,
            *part.get(13)?,
            *part.first()?,
            *part.get(5)?,
        ))
    } else {
        let part = numbers(transform.strip_prefix("matrix(")?);
        Some((*part.get(4)?, *part.get(5)?, *part.first()?, *part.get(3)?))
    }
}

/// How far the element's own transform moves it.
pub(crate) fn drawn_offset(element: &Element) -> Point {
    let moved = computed(element).and_then(|style| transform_of(&style));
    moved.map_or(Point::default(), |(x, y, ..)| Point::new(x, y))
}

/// Where the element would be without its own transform.
pub(crate) fn resting_rect(element: &Element) -> Rect {
    let rect = drawn_rect(element);
    let Some(style) = computed(element) else {
        return rect;
    };
    let Some((x, y, scale_x, scale_y)) = transform_of(&style) else {
        return rect;
    };
    if (scale_x, scale_y) == (1.0, 1.0) {
        return rect.moved(Point::new(-x, -y));
    }
    let origin = value(&style, "transform-origin");
    let mut origin = origin.split(' ').map(|part| {
        part.trim_end_matches("px")
            .parse::<f64>()
            .unwrap_or_default()
    });
    let (origin_x, origin_y) = (
        origin.next().unwrap_or_default(),
        origin.next().unwrap_or_default(),
    );
    let unscaled = |size: f64, scale: f64| if scale == 0.0 { size } else { size / scale };
    Rect {
        left: rect.left - x - (1.0 - scale_x) * origin_x,
        top: rect.top - y - (1.0 - scale_y) * origin_y,
        width: unscaled(rect.width, scale_x),
        height: unscaled(rect.height, scale_y),
    }
}

fn is_page(element: &Element) -> bool {
    document()
        .and_then(|document| document.scrolling_element())
        .as_ref()
        == Some(element)
}

/// Every element the given one scrolls with, innermost first, the page itself last. Stops at a fixed one.
pub(crate) fn scrollers_of(element: &Element) -> Vec<Element> {
    let page = document().and_then(|document| document.scrolling_element());
    let mut found = Vec::new();
    let mut current = Some(element.clone());
    while let Some(node) = current {
        if node.dyn_ref::<HtmlElement>().is_none() {
            return found;
        }
        if let Some(style) = computed(&node) {
            let scrolls = |name: &str| {
                let overflow = value(&style, name);
                overflow.contains("auto") || overflow.contains("scroll")
            };
            if node != *element && (scrolls("overflow-x") || scrolls("overflow-y")) {
                found.push(node.clone());
            }
            if value(&style, "position") == "fixed" {
                return found;
            }
        }
        current = node.parent_element();
    }
    found.extend(page.filter(|page| !found.contains(page)));
    found
}

pub(crate) fn scroll_offset(scroller: &Element) -> Point {
    let scroller = scroller.unchecked_ref::<Fractions>();
    Point::new(scroller.scroll_left(), scroller.scroll_top())
}

/// Where the pointer is.
pub(crate) fn point_of(event: &PointerEvent) -> Point {
    let event = event.unchecked_ref::<Fractions>();
    Point::new(event.client_x(), event.client_y())
}

pub(crate) fn window_rect() -> Rect {
    let size = |value: Option<JsValue>| value.and_then(|value| value.as_f64()).unwrap_or_default();
    let window = window();
    Rect {
        left: 0.0,
        top: 0.0,
        width: size(window.as_ref().and_then(|window| window.inner_width().ok())),
        height: size(
            window
                .as_ref()
                .and_then(|window| window.inner_height().ok()),
        ),
    }
}

pub(crate) fn scroller(element: &Element) -> Scroller {
    let page = is_page(element);
    let rect = if page {
        window_rect()
    } else {
        drawn_rect(element)
    };
    let (width, height) = if page {
        (rect.width, rect.height)
    } else {
        (
            f64::from(element.client_width()),
            f64::from(element.client_height()),
        )
    };
    Scroller {
        rect,
        inner: Point::new(width, height),
        offset: scroll_offset(element),
        limit: Point::new(
            f64::from(element.scroll_width()) - width,
            f64::from(element.scroll_height()) - height,
        ),
    }
}

pub(crate) fn scroll_by(scroller: &Element, by: Point) {
    scroller.scroll_by_with_x_and_y(by.x, by.y);
}

pub(crate) fn glide_to(scroller: &Element, offset: Point) {
    let options = ScrollToOptions::new();
    options.set_left(offset.x);
    options.set_top(offset.y);
    options.set_behavior(ScrollBehavior::Smooth);
    scroller.scroll_to_with_scroll_to_options(&options);
}

/// Brings an element that is wholly outside the window back to its middle.
pub(crate) fn show_if_outside(element: &Element, rect: Rect) {
    let window = window_rect();
    let outside = rect.bottom() <= 0.0
        || rect.right() <= 0.0
        || rect.top >= window.height
        || rect.left >= window.width;
    if outside && !scrollers_of(element).is_empty() {
        let options = ScrollIntoViewOptions::new();
        options.set_block(ScrollLogicalPosition::Center);
        options.set_inline(ScrollLogicalPosition::Center);
        element.scroll_into_view_with_scroll_into_view_options(&options);
    }
}

pub(crate) fn has_focus(element: &Element) -> bool {
    document()
        .and_then(|document| document.active_element())
        .as_ref()
        == Some(element)
}

/// Gives the keyboard to the element, or to the first one in it that takes it. False when none does.
pub(crate) fn focus_first(element: &Element) -> bool {
    let target = if element.matches(FOCUSABLE).unwrap_or(false) {
        Some(element.clone())
    } else {
        element.query_selector(FOCUSABLE).ok().flatten()
    };
    let target = target.and_then(|target| target.dyn_into::<HtmlElement>().ok());
    target.is_some_and(|target| target.focus().is_ok())
}

/// What has the keyboard, when that is the element or something in it.
pub(crate) fn focus_in(element: &Element) -> Option<HtmlElement> {
    let active = document()?.active_element()?;
    let is_inside = element.contains(Some(&active));
    is_inside.then(|| active.dyn_into().ok()).flatten()
}

/// Gives the keyboard to the element when nothing on the page has it. Nothing scrolls for it.
pub(crate) fn focus_if_none(element: &HtmlElement) {
    let active = document().and_then(|document| document.active_element());
    if active.is_some_and(|active| active.tag_name() != "BODY") {
        return;
    }
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    // An element that is gone takes no keyboard.
    let _ = element.focus_with_options(&options);
}

pub(crate) fn clear_selection() {
    if let Some(selection) = window().and_then(|window| window.get_selection().ok().flatten()) {
        // Fails only when there is no selection to clear.
        let _ = selection.remove_all_ranges();
    }
}

pub(crate) fn contains(element: &Element, event: &Event) -> bool {
    let target = event
        .target()
        .and_then(|target| target.dyn_into::<Node>().ok());
    target.is_some_and(|target| element.contains(Some(&target)))
}

/// Whether nothing on the page had the keyboard.
pub(crate) fn is_at_body(event: &Event) -> bool {
    let target = event
        .target()
        .and_then(|target| target.dyn_into::<Element>().ok());
    target.is_some_and(|target| target.tag_name() == "BODY")
}

/// Reading a size makes the browser apply what was written before it.
pub(crate) fn apply_styles(element: &Element) {
    let _ = element.client_width();
}

/// Takes the element from one transform to another in 250 ms, and then calls back.
pub(crate) fn slide(element: &Element, from: &str, to: &str, finished: impl FnOnce() + 'static) {
    let keyframe = |text: &str| {
        let keyframe = js_sys::Object::new();
        set(&keyframe, "transform", &text.into());
        keyframe
    };
    let options = js_sys::Object::new();
    set(&options, "duration", &250.into());
    set(&options, "easing", &"ease".into());
    set(&options, "fill", &"forwards".into());
    let keyframes = js_sys::Array::of2(&keyframe(from), &keyframe(to));
    element
        .unchecked_ref::<Animated>()
        .play(&keyframes, &options)
        .set_on_finish(&Closure::once_into_js(finished));
}

fn set(object: &js_sys::Object, name: &str, value: &JsValue) {
    // Fails only on a frozen object, and these are new.
    let _ = js_sys::Reflect::set(object, &name.into(), value);
}

/// Listens until it is dropped. A handler may drop its own listener.
pub(crate) struct Listener {
    target: EventTarget,
    name: &'static str,
    capture: bool,
    handler: Closure<dyn FnMut(Event)>,
}

impl Listener {
    pub(crate) fn new(
        target: &EventTarget,
        name: &'static str,
        capture: bool,
        handler: impl FnMut(Event) + 'static,
    ) -> Self {
        let handler = Closure::<dyn FnMut(Event)>::new(handler);
        let options = AddEventListenerOptions::new();
        options.set_capture(capture);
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
            capture,
            handler,
        }
    }

    /// A scroll of `scroller`. The page's own scroll is told to the document.
    pub(crate) fn on_scroll(
        scroller: &Element,
        handler: impl FnMut(Event) + 'static,
    ) -> Option<Self> {
        let target: EventTarget = if is_page(scroller) {
            document()?.into()
        } else {
            scroller.clone().into()
        };
        Some(Self::new(&target, "scroll", false, handler))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.name,
            self.handler.as_ref().unchecked_ref(),
            self.capture,
        );
    }
}

/// Calls back every `milliseconds` until it is dropped.
pub(crate) struct Every {
    id: f64,
    _call: Closure<dyn FnMut()>,
}

impl Every {
    pub(crate) fn new(milliseconds: i32, call: impl FnMut() + 'static) -> Option<Self> {
        let call = Closure::<dyn FnMut()>::new(call);
        window()?;
        let id = page_timers::set_interval(call.as_ref().unchecked_ref(), milliseconds);
        Some(Self { id, _call: call })
    }
}

impl Drop for Every {
    fn drop(&mut self) {
        if window().is_some() {
            page_timers::clear_interval(self.id);
        }
    }
}

/// Calls back once, after `milliseconds`.
pub(crate) fn after(milliseconds: i32, call: impl FnOnce() + 'static) {
    if let Some(window) = window() {
        let call = Closure::once_into_js(call);
        // Fails only for a handler that is not a function.
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            call.unchecked_ref(),
            milliseconds,
        );
    }
}

pub(crate) fn next_frame(call: impl FnOnce() + 'static) {
    if let Some(window) = window() {
        let call = Closure::once_into_js(call);
        let _ = window.request_animation_frame(call.unchecked_ref());
    }
}

/// Hears which elements changed size until it is dropped. The browser also reports each one as soon as it is
/// watched.
pub(crate) struct Resizes {
    observer: ResizeObserver,
    _call: Closure<dyn FnMut(js_sys::Array)>,
}

impl Resizes {
    pub(crate) fn new(mut call: impl FnMut(Element) + 'static) -> Option<Self> {
        let hear = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            for entry in entries.iter() {
                call(entry.unchecked_ref::<ResizeObserverEntry>().target());
            }
        });
        let observer = ResizeObserver::new(hear.as_ref().unchecked_ref()).ok()?;
        Some(Self {
            observer,
            _call: hear,
        })
    }

    pub(crate) fn watch(&self, element: &Element) {
        self.observer.observe(element);
    }
}

impl Drop for Resizes {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// Hears that something came into or left an element around the given one, until it is dropped.
struct Insertions {
    observer: ChangeObserver,
    _call: Closure<dyn FnMut(js_sys::Array)>,
}

impl Insertions {
    fn around(element: &Element, call: impl Fn() + 'static) -> Option<Self> {
        let body = document()?.body()?;
        let inner = element.clone();
        let hear = Closure::<dyn FnMut(js_sys::Array)>::new(move |changes: js_sys::Array| {
            let mut targets = changes
                .iter()
                .map(|change| change.unchecked_ref::<Change>().target());
            if targets.any(|target| target.contains(Some(&inner))) {
                call();
            }
        });
        let observer = ChangeObserver::new(hear.as_ref().unchecked_ref());
        let options = js_sys::Object::new();
        set(&options, "childList", &true.into());
        set(&options, "subtree", &true.into());
        observer.observe(&body, &options);
        Some(Self {
            observer,
            _call: hear,
        })
    }
}

impl Drop for Insertions {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// Hears that an element has another size, or that something came into or left an element around it.
pub(crate) struct PlaceWatch {
    element: Element,
    _sizes: Option<Resizes>,
    _insertions: Option<Insertions>,
}

impl PlaceWatch {
    pub(crate) fn new(element: Element, call: impl Fn() + Clone + 'static) -> Self {
        let resized = call.clone();
        let sizes = Resizes::new(move |_| resized());
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        Self {
            _sizes: sizes,
            _insertions: Insertions::around(&element, call),
            element,
        }
    }

    pub(crate) fn is_of(&self, element: &Element) -> bool {
        self.element == *element
    }
}

/// Tells which element changed size, 25 ms after its last change, until it is dropped.
pub(crate) struct SizeWatch {
    resizes: Resizes,
    /// The place of each element in `changes`.
    places: js_sys::Map,
    changes: Changes,
}

/// How often the browser reported each element. The first report is no change.
type Changes = Rc<RefCell<Vec<usize>>>;

impl SizeWatch {
    pub(crate) fn new(call: impl Fn(&Element) + 'static) -> Option<Self> {
        let call = Rc::new(call);
        let (places, changes) = (js_sys::Map::new(), Changes::default());
        let known = (places.clone(), changes.clone());
        let resizes = Resizes::new(move |element| {
            let (places, changes) = &known;
            let Some(place) = place_in(places, &element) else {
                return;
            };
            let reported = match changes.borrow_mut().get_mut(place) {
                Some(reported) => {
                    *reported += 1;
                    *reported
                }
                None => return,
            };
            if reported == 1 {
                return;
            }
            let (call, changes) = (call.clone(), changes.clone());
            after(25, move || {
                let is_last = changes.borrow().get(place) == Some(&reported);
                if is_last {
                    call(&element);
                }
            });
        })?;
        Some(Self {
            resizes,
            places,
            changes,
        })
    }

    /// Does nothing for an element it watches already.
    pub(crate) fn watch(&self, element: &Element) {
        if place_in(&self.places, element).is_some() {
            return;
        }
        let mut changes = self.changes.borrow_mut();
        self.places.set(element, &(changes.len() as f64).into());
        changes.push(0);
        self.resizes.watch(element);
    }
}

fn place_in(places: &js_sys::Map, element: &Element) -> Option<usize> {
    // Counted up from 0 by `watch`, so it is always a whole number.
    places.get(element).as_f64().map(|place| place as usize)
}

impl Drop for SizeWatch {
    fn drop(&mut self) {
        // A change that still waits is told to nobody.
        self.changes.borrow_mut().clear();
    }
}
