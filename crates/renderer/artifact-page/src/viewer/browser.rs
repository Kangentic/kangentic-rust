//! The browser the viewer runs in. It passes every call and every event on, and decides nothing.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};

use js_sys::futures::{JsFuture, spawn_local};
use js_sys::{Array, Function, JSON, Object, Promise, Reflect};
use kangentic_shared_content::artifacts::designer_sign::designer_breath_start;
use kangentic_shared_content::artifacts::view_zoom::WheelTurn;
use kangentic_shared_content::artifacts::viewer_protocol::VIEWER_GLOBAL;
use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    AddEventListenerOptions, Document, Element, Event, EventTarget, FocusOptions,
    HtmlButtonElement, HtmlElement, HtmlIFrameElement, HtmlImageElement, KeyboardEvent,
    MessageEvent, MouseEvent, RequestCache, RequestInit, ResizeObserver, Response, UrlSearchParams,
    Window,
};

use super::{
    BoardPress, Bounds, ButtonEvent, Command, Fetch, Fetched, GESTURE_KEY, GESTURE_KEYS, KeyEvent,
    MESSAGE_KEYS, Message, PRESSED_KEY, PRESSED_KEYS, Page, Part, PointerEvent, Timer, Verdict,
    Viewer, WheelEvent,
};
use crate::loose::Loose;
use crate::view_math::Size;

#[wasm_bindgen]
extern "C" {
    /// `CSSAnimation`, which `web-sys` offers only behind a build flag.
    #[wasm_bindgen(js_name = CSSAnimation)]
    type CssAnimation;
}

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
/// How deep a command's argument is read. The deepest the viewer needs is a number of a point in a mark's stroke.
const DEEPEST_VALUE: u32 = 8;

type Held = Box<dyn FnOnce(&mut Viewer<Browser>)>;

/// The one viewer of the page, and the events that came while it was changing something.
struct Running {
    viewer: RefCell<Viewer<Browser>>,
    held: RefCell<VecDeque<Held>>,
}

impl Running {
    /// Runs something on the viewer now. `None` in the middle of a change, where no such event comes.
    fn now<R>(&self, act: impl FnOnce(&mut Viewer<Browser>) -> R) -> Option<R> {
        let result = match self.viewer.try_borrow_mut() {
            Ok(mut viewer) => act(&mut viewer),
            Err(_) => return None,
        };
        self.run_held();
        Some(result)
    }

    /// Runs something on the viewer once it is not in the middle of a change.
    fn soon(&self, act: Held) {
        self.held.borrow_mut().push_back(act);
        self.run_held();
    }

    fn run_held(&self) {
        while let Ok(mut viewer) = self.viewer.try_borrow_mut() {
            let next = self.held.borrow_mut().pop_front();
            let Some(act) = next else { return };
            act(&mut viewer);
        }
    }
}

/// The callbacks the browser gets over and over. One of each lasts as long as the page.
struct Callbacks {
    timer: Function,
    frame: Function,
    load: Function,
    button: Function,
}

pub struct Browser {
    window: Window,
    document: Document,
    query: Option<UrlSearchParams>,
    callbacks: Callbacks,
    running: Weak<Running>,
    /// Each running timer's own number, and the browser's.
    timers: RefCell<HashMap<Timer, (u32, i32)>>,
    timer_count: Cell<u32>,
    frame: Cell<Option<i32>>,
}

fn html(node: &Element) -> &HtmlElement {
    node.unchecked_ref()
}

fn function<Argument: wasm_bindgen::convert::FromWasmAbi + 'static>(
    call: impl Fn(Argument) + 'static,
) -> Function {
    let closure = Closure::<dyn Fn(Argument)>::new(call);
    closure.into_js_value().unchecked_into()
}

fn reads(value: &JsValue, key: &str) -> JsValue {
    Reflect::get(value, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

/// A value that holds no other. `None` for an object, and for what [`Loose`] has no name for.
fn single(value: &JsValue) -> Option<Loose> {
    if value.is_undefined() {
        Some(Loose::Missing)
    } else if value.is_null() {
        Some(Loose::Null)
    } else if let Some(value) = value.as_bool() {
        Some(Loose::Bool(value))
    } else if let Some(value) = value.as_f64() {
        Some(Loose::Number(value))
    } else {
        value.as_string().map(Loose::Text)
    }
}

fn loose(value: &JsValue, depth: u32) -> Loose {
    if depth == 0 {
        Loose::Missing
    } else if let Some(value) = single(value) {
        value
    } else if let Some(items) = value.dyn_ref::<Array>() {
        Loose::List(items.iter().map(|item| loose(&item, depth - 1)).collect())
    } else if value.is_object() {
        let keys = Object::keys(value.unchecked_ref::<Object>());
        let names = keys.iter().filter_map(|key| key.as_string());
        let entry = |name: String| {
            let read = loose(&reads(value, &name), depth - 1);
            (name, read)
        };
        Loose::Record(names.map(entry).collect())
    } else {
        Loose::Missing
    }
}

fn is_record(value: &JsValue) -> bool {
    value.is_object() && !Array::is_array(value)
}

/// What a page posted. An agent wrote that page, and what it posts can be huge or hold itself. So only the
/// keys the viewer knows are read, and nothing inside them but a gesture's own and an answer's.
fn posted(value: &JsValue) -> Loose {
    if !is_record(value) {
        return Loose::Missing;
    }
    let read = |key: &str| {
        let own = reads(value, key);
        let inner: &[&str] = match key {
            GESTURE_KEY => &GESTURE_KEYS,
            PRESSED_KEY => &PRESSED_KEYS,
            _ => &[],
        };
        let read = if !inner.is_empty() && is_record(&own) {
            let read = |key: &str| {
                (
                    key.to_owned(),
                    single(&reads(&own, key)).unwrap_or_default(),
                )
            };
            Loose::Record(inner.iter().copied().map(read).collect())
        } else {
            let is_there = || Reflect::has(value, &key.into()).unwrap_or(false);
            match single(&own).unwrap_or_default() {
                Loose::Missing if is_there() => Loose::UNREADABLE,
                read => read,
            }
        };
        (key.to_owned(), read)
    };
    Loose::Record(MESSAGE_KEYS.map(read).into())
}

fn to_js(value: &serde_json::Value) -> JsValue {
    JSON::parse(&value.to_string()).map_or(JsValue::NULL, Into::into)
}

fn obey(event: &Event, verdict: Option<Verdict>) {
    let verdict = verdict.unwrap_or_default();
    if verdict.prevent {
        event.prevent_default();
    }
    if verdict.stop {
        event.stop_immediate_propagation();
    }
}

fn size(width: i32, height: i32) -> Size {
    Size::new(f64::from(width), f64::from(height))
}

impl Browser {
    fn new(window: Window, document: Document, running: Weak<Running>) -> Self {
        let on_timer = {
            let running = running.clone();
            function(move |number: f64| {
                if let Some(running) = running.upgrade() {
                    running.now(|viewer| {
                        if let Some(timer) = viewer.page().take_timer(number) {
                            viewer.on_timer(timer);
                        }
                    });
                }
            })
        };
        let on_frame = {
            let running = running.clone();
            function(move |now: f64| {
                if let Some(running) = running.upgrade() {
                    running.now(|viewer| {
                        viewer.page().frame.set(None);
                        viewer.on_frame(now);
                    });
                }
            })
        };
        let on_load = {
            let running = running.clone();
            function(move |event: Event| {
                if let (Some(running), Some(frame)) = (running.upgrade(), listener_of(&event)) {
                    running.soon(Box::new(move |viewer| viewer.on_frame_loaded(&frame)));
                }
            })
        };
        let on_button = {
            let running = running.clone();
            function(move |event: Event| {
                if let (Some(running), Some(button)) = (running.upgrade(), listener_of(&event)) {
                    pass_button_event(&running, &event, button);
                }
            })
        };
        let query = window.location().search().ok();
        Self {
            window,
            document,
            query: query.and_then(|text| UrlSearchParams::new_with_str(&text).ok()),
            callbacks: Callbacks {
                timer: on_timer,
                frame: on_frame,
                load: on_load,
                button: on_button,
            },
            running,
            timers: RefCell::default(),
            timer_count: Cell::new(0),
            frame: Cell::new(None),
        }
    }

    fn take_timer(&self, number: f64) -> Option<Timer> {
        let mut timers = self.timers.borrow_mut();
        let is_it = |(_, (own, _)): &(&Timer, &(u32, i32))| f64::from(*own) == number;
        let timer = timers.iter().find(is_it).map(|(timer, _)| *timer)?;
        timers.remove(&timer);
        Some(timer)
    }

    /// An element `index.html` holds.
    fn by_id(&self, id: &str) -> Element {
        // Without it the page is not the viewer's, so an element nobody sees stands in.
        self.document
            .get_element_by_id(id)
            .unwrap_or_else(|| self.create("div"))
    }
}

fn listener_of(event: &Event) -> Option<Element> {
    event.current_target()?.dyn_into().ok()
}

fn pass_button_event(running: &Rc<Running>, event: &Event, button: Element) {
    let happened = match event.type_().as_str() {
        "click" => ButtonEvent::Click,
        "pointerenter" => ButtonEvent::PointerEnter,
        "pointerleave" => ButtonEvent::PointerLeave,
        "pointerdown" => ButtonEvent::PointerDown,
        "focus" => ButtonEvent::Focus,
        "blur" => ButtonEvent::Blur,
        _ => ButtonEvent::KeyDown {
            is_escape: reads(event, "key").as_string().as_deref() == Some("Escape"),
        },
    };
    if matches!(happened, ButtonEvent::Focus | ButtonEvent::Blur) {
        running.soon(Box::new(move |viewer| {
            viewer.on_button(&button, happened);
        }));
    } else {
        obey(
            event,
            running.now(|viewer| viewer.on_button(&button, happened)),
        );
    }
}

impl Page for Browser {
    type Node = Element;
    type Window = JsValue;

    fn part(&self, part: Part) -> Element {
        match part {
            Part::Root => self.document.document_element(),
            Part::Body => self.document.body().map(Into::into),
            Part::Canvas => Some(self.by_id("canvas")),
            Part::Layer => Some(self.by_id("layer")),
            Part::DesignerDots => Some(self.by_id("designer-dots")),
            Part::DesignerEdge => Some(self.by_id("designer-edge")),
            Part::Document => Some(self.by_id("document")),
        }
        .unwrap_or_else(|| self.create("div"))
    }

    #[expect(
        clippy::expect_used,
        reason = "it fails only for a name that is no tag, and every tag here is a constant"
    )]
    fn create(&self, tag: &str) -> Element {
        self.document.create_element(tag).expect("a tag")
    }

    #[expect(
        clippy::expect_used,
        reason = "it fails only for a name that is no tag, and every tag here is a constant"
    )]
    fn create_svg(&self, tag: &str) -> Element {
        self.document
            .create_element_ns(Some(SVG_NAMESPACE), tag)
            .expect("a tag")
    }

    fn append(&self, parent: &Element, child: &Element) {
        // It fails only for an element that would then be in itself.
        let _ = parent.append_child(child);
    }

    fn append_text(&self, parent: &Element, text: &str) {
        // Every element takes a text.
        let _ = parent.append_child(&self.document.create_text_node(text));
    }

    fn clear(&self, node: &Element) {
        node.set_text_content(None);
    }

    fn remove(&self, node: &Element) {
        node.remove();
    }

    fn children(&self, node: &Element) -> Vec<Element> {
        let children = node.children();
        (0..children.length())
            .filter_map(|index| children.item(index))
            .collect()
    }

    fn parent(&self, node: &Element) -> Option<Element> {
        node.parent_element()
    }

    fn contains(&self, ancestor: &Element, node: &Element) -> bool {
        ancestor.contains(Some(node))
    }

    fn is_connected(&self, node: &Element) -> bool {
        node.is_connected()
    }

    fn closest(&self, node: &Element, class: &str) -> Option<Element> {
        node.closest(&format!(".{class}")).ok().flatten()
    }

    fn find(&self, node: &Element, selector: &str) -> Option<Element> {
        node.query_selector(selector).ok().flatten()
    }

    fn can_move(&self) -> bool {
        reads(&self.by_id("layer"), "moveBefore").is_function()
    }

    fn move_before(&self, parent: &Element, node: &Element, before: Option<&Element>) {
        let before = before.map_or(JsValue::NULL, |before| before.into());
        if let Ok(move_before) = reads(parent, "moveBefore").dyn_into::<Function>() {
            // One that cannot be moved stays where it is, and only the order of Tab is off.
            let _ = move_before.call2(parent, node, &before);
        }
    }

    fn attribute(&self, node: &Element, name: &str) -> Option<String> {
        node.get_attribute(name)
    }

    fn set_attribute(&self, node: &Element, name: &str, value: &str) {
        let _ = node.set_attribute(name, value);
    }

    fn remove_attribute(&self, node: &Element, name: &str) {
        let _ = node.remove_attribute(name);
    }

    fn set_style(&self, node: &Element, property: &str, value: &str) {
        let _ = html(node).style().set_property(property, value);
    }

    fn client_size(&self, node: &Element) -> Size {
        size(node.client_width(), node.client_height())
    }

    fn offset_size(&self, node: &Element) -> Size {
        size(html(node).offset_width(), html(node).offset_height())
    }

    fn bounds(&self, node: &Element) -> Bounds {
        let bounds = node.get_bounding_client_rect();
        Bounds {
            left: bounds.left(),
            top: bounds.top(),
            width: bounds.width(),
            height: bounds.height(),
        }
    }

    fn window_size(&self) -> Size {
        let read = |value: Result<JsValue, JsValue>| value.ok().and_then(|value| value.as_f64());
        Size::new(
            read(self.window.inner_width()).unwrap_or(0.0),
            read(self.window.inner_height()).unwrap_or(0.0),
        )
    }

    fn focus(&self, node: &Element) {
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        let _ = html(node).focus_with_options(&options);
    }

    fn focused(&self) -> Option<Element> {
        self.document.active_element()
    }

    fn is_focus_visible(&self, node: &Element) -> bool {
        node.matches(":focus-visible").unwrap_or(false)
    }

    fn capture_pointer(&self, pointer: i32) {
        let _ = self.by_id("canvas").set_pointer_capture(pointer);
    }

    fn watch_button(&self, button: &Element) {
        for name in [
            "click",
            "pointerenter",
            "pointerleave",
            "pointerdown",
            "focus",
            "blur",
            "keydown",
        ] {
            let _ = button.add_event_listener_with_callback(name, &self.callbacks.button);
        }
    }

    fn watch_frame(&self, frame: &Element) {
        let once = AddEventListenerOptions::new();
        once.set_once(true);
        let load = &self.callbacks.load;
        let _ = frame
            .add_event_listener_with_callback_and_add_event_listener_options("load", load, &once);
    }

    fn is_window_of(&self, window: &JsValue, frame: &Element) -> bool {
        let own = frame.unchecked_ref::<HtmlIFrameElement>().content_window();
        own.map_or(JsValue::NULL, Into::into) == *window
    }

    fn post_press(&self, frame: &Element, press: &BoardPress) {
        let Some(window) = frame.unchecked_ref::<HtmlIFrameElement>().content_window() else {
            return;
        };
        // A sandboxed page has no origin to name, and the message holds nothing but a place on that page.
        let _ = window.post_message(&to_js(&press.message()), "*");
    }

    fn is_frame(&self, node: &Element) -> bool {
        node.is_instance_of::<HtmlIFrameElement>()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "every wait is a constant of a few seconds"
    )]
    fn start_timer(&self, timer: Timer, milliseconds: f64) {
        self.stop_timer(timer);
        let number = self.timer_count.get() + 1;
        self.timer_count.set(number);
        let started = self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_1(
                &self.callbacks.timer,
                milliseconds as i32,
                &number.into(),
            );
        if let Ok(id) = started {
            self.timers.borrow_mut().insert(timer, (number, id));
        }
    }

    fn stop_timer(&self, timer: Timer) {
        if let Some((_, id)) = self.timers.borrow_mut().remove(&timer) {
            self.window.clear_timeout_with_handle(id);
        }
    }

    fn request_frame(&self) {
        self.cancel_frame();
        let requested = self.window.request_animation_frame(&self.callbacks.frame);
        self.frame.set(requested.ok());
    }

    fn cancel_frame(&self) {
        if let Some(frame) = self.frame.take() {
            let _ = self.window.cancel_animation_frame(frame);
        }
    }

    fn after_paint(&self, then: Box<dyn FnOnce()>) {
        let window = self.window.clone();
        let second = Closure::once_into_js(then);
        let first = Closure::once_into_js(move || {
            let _ = window.request_animation_frame(second.unchecked_ref());
        });
        let _ = self.window.request_animation_frame(first.unchecked_ref());
    }

    fn now(&self) -> f64 {
        self.window.performance().map_or(0.0, |clock| clock.now())
    }

    fn wall_clock(&self) -> f64 {
        js_sys::Date::now()
    }

    fn fetch(&self, url: &str, fresh: bool, fetch: Fetch) {
        let init = RequestInit::new();
        init.set_cache(if fresh {
            RequestCache::NoStore
        } else {
            RequestCache::NoCache
        });
        let request = self.window.fetch_with_str_and_init(url, &init);
        let running = self.running.clone();
        spawn_local(async move {
            let fetched = read_answer(request).await;
            if let Some(running) = running.upgrade() {
                running.soon(Box::new(move |viewer| viewer.on_fetched(fetch, fetched)));
            }
        });
    }

    fn decode(&self, image: &Element, request: u32) {
        let decoded = image.unchecked_ref::<HtmlImageElement>().decode();
        let running = self.running.clone();
        spawn_local(async move {
            let is_decoded = JsFuture::from(decoded).await.is_ok();
            if let Some(running) = running.upgrade().filter(|_| is_decoded) {
                running.soon(Box::new(move |viewer| viewer.on_picture(request)));
            }
        });
    }

    fn query(&self, name: &str) -> Option<String> {
        self.query.as_ref()?.get(name)
    }

    fn resolve(&self, relative: &str) -> String {
        let base = self.window.location().href().unwrap_or_default();
        web_sys::Url::new_with_base(relative, &base)
            .map(|url| url.href())
            .unwrap_or_default()
    }

    fn prefers_reduced_motion(&self) -> bool {
        let query = self.window.match_media("(prefers-reduced-motion: reduce)");
        query.ok().flatten().is_some_and(|query| query.matches())
    }

    fn anchor_breath(&self, node: &Element) {
        let Some(clock) = self.window.performance() else {
            return;
        };
        let options = Object::new();
        // A new object takes every property.
        let _ = Reflect::set(&options, &"subtree".into(), &JsValue::TRUE);
        let Ok(ask) = reads(node, "getAnimations").dyn_into::<Function>() else {
            return;
        };
        let Ok(found) = ask.call1(node, &options) else {
            return;
        };
        let start = designer_breath_start(clock.time_origin()).into();
        for animation in Array::from(&found) {
            // The fade is a transition, which keeps its own start.
            if animation.is_instance_of::<CssAnimation>() {
                // An animation takes every start.
                let _ = Reflect::set(&animation, &"startTime".into(), &start);
            }
        }
    }

    fn supports_color(&self, text: &str) -> bool {
        web_sys::css::supports_with_value("color", text).unwrap_or(false)
    }
}

async fn read_answer(request: Promise) -> Option<Fetched> {
    let response: Response = JsFuture::from(request).await.ok()?.dyn_into().ok()?;
    let text = if response.ok() {
        let text = JsFuture::from(response.text().ok()?).await.ok()?;
        text.as_string()?
    } else {
        String::new()
    };
    Some(Fetched {
        status: response.status(),
        text,
    })
}

/// Where an event is on the page. On a scaled display a pointer is between two whole pixels, and `web-sys`
/// reads `clientX` as a whole number, so its getter would make a drag jump.
fn position(event: &MouseEvent) -> (f64, f64) {
    let read = |name: &str| {
        Reflect::get(event, &name.into())
            .ok()
            .and_then(|value| value.as_f64())
            .unwrap_or_default()
    };
    (read("clientX"), read("clientY"))
}

fn pointer_event(event: &web_sys::PointerEvent) -> Option<PointerEvent<Element>> {
    let (x, y) = position(event);
    Some(PointerEvent {
        target: target_of(event)?,
        pointer: event.pointer_id(),
        button: event.button(),
        x,
        y,
    })
}

fn target_of(event: &Event) -> Option<Element> {
    event.target()?.dyn_into().ok()
}

fn key_event(event: &KeyboardEvent) -> KeyEvent {
    KeyEvent {
        keys: ComboKeyState {
            key: event.key(),
            code: event.code(),
            ctrl_key: event.ctrl_key(),
            meta_key: event.meta_key(),
            alt_key: event.alt_key(),
            shift_key: event.shift_key(),
        },
        repeat: event.repeat(),
        on_button: target_of(event)
            .is_some_and(|target| target.is_instance_of::<HtmlButtonElement>()),
    }
}

/// Listens for an event for as long as the page lives.
fn listen<Heard>(
    running: &Rc<Running>,
    target: &EventTarget,
    name: &str,
    capture: bool,
    hear: impl Fn(&mut Viewer<Browser>, &Heard) -> Verdict + 'static,
) where
    Heard: JsCast + AsRef<Event> + 'static,
{
    let running = Rc::clone(running);
    let listener = function(move |event: Event| {
        let heard = event.unchecked_ref::<Heard>();
        obey(&event, running.now(|viewer| hear(viewer, heard)));
    });
    let options = AddEventListenerOptions::new();
    options.set_capture(capture);
    options.set_passive(false);
    let _ = target
        .add_event_listener_with_callback_and_add_event_listener_options(name, &listener, &options);
}

fn listen_to_pointer(
    running: &Rc<Running>,
    canvas: &Element,
    name: &str,
    hear: impl Fn(&mut Viewer<Browser>, &PointerEvent<Element>) -> Verdict + 'static,
) {
    listen(
        running,
        canvas,
        name,
        false,
        move |viewer, event: &web_sys::PointerEvent| {
            pointer_event(event).map_or(Verdict::PASS, |event| hear(viewer, &event))
        },
    );
}

fn listen_to_canvas(running: &Rc<Running>, canvas: &Element) {
    listen(
        running,
        canvas,
        "contextmenu",
        false,
        |viewer, event: &MouseEvent| {
            let (x, y) = position(event);
            viewer.on_context_menu(target_of(event).as_ref(), x, y)
        },
    );
    listen(
        running,
        canvas,
        "wheel",
        false,
        |viewer, event: &web_sys::WheelEvent| {
            let (x, y) = position(event);
            viewer.on_wheel(&WheelEvent {
                turn: WheelTurn {
                    delta_mode: event.delta_mode(),
                    delta_x: event.delta_x(),
                    delta_y: event.delta_y(),
                    shift_key: event.shift_key(),
                },
                zooms: event.ctrl_key() || event.meta_key(),
                x,
                y,
            })
        },
    );
    listen_to_pointer(running, canvas, "pointerdown", |viewer, event| {
        viewer.on_pointer_down(event)
    });
    listen_to_pointer(running, canvas, "pointermove", |viewer, event| {
        viewer.on_pointer_move(event);
        Verdict::PASS
    });
    listen_to_pointer(running, canvas, "pointerup", |viewer, event| {
        viewer.on_pointer_up(event);
        Verdict::PASS
    });
    listen_to_pointer(running, canvas, "pointercancel", |viewer, event| {
        viewer.on_pointer_cancel(event);
        Verdict::PASS
    });
    listen(
        running,
        canvas,
        "dblclick",
        false,
        |viewer, event: &MouseEvent| {
            if let Some(target) = target_of(event) {
                let (x, y) = position(event);
                viewer.on_double_click(&target, x, y);
            }
            Verdict::PASS
        },
    );
    listen(
        running,
        canvas,
        "click",
        false,
        |viewer, event: &MouseEvent| {
            viewer.on_click(event.detail());
            Verdict::PASS
        },
    );
}

fn listen_to_window(running: &Rc<Running>, window: &Window) {
    listen(
        running,
        window,
        "mouseup",
        false,
        |viewer, event: &MouseEvent| viewer.on_mouse_up(event.button()),
    );
    listen(running, window, "pointerdown", true, |viewer, _: &Event| {
        viewer.on_any_press(false)
    });
    listen(
        running,
        window,
        "keydown",
        true,
        |viewer, event: &KeyboardEvent| viewer.on_any_press(event.key() == "Escape"),
    );
    listen(
        running,
        window,
        "message",
        false,
        |viewer, event: &MessageEvent| {
            viewer.on_message(&Message {
                source: reads(event, "source"),
                data: posted(&event.data()),
            });
            Verdict::PASS
        },
    );
    listen(
        running,
        window,
        "keydown",
        false,
        |viewer, event: &KeyboardEvent| viewer.on_key_down(&key_event(event)),
    );
    listen(
        running,
        window,
        "keyup",
        false,
        |viewer, event: &KeyboardEvent| {
            viewer.on_key_up(&event.key());
            Verdict::PASS
        },
    );
    // Focusing the canvas can blur the window in the middle of a change.
    let blurred = Rc::clone(running);
    let on_blur = function(move |_: Event| blurred.soon(Box::new(Viewer::on_window_blur)));
    let _ = window.add_event_listener_with_callback("blur", &on_blur);
}

/// One method of `window.__kngViewer`.
fn method(running: &Rc<Running>, command: Command) -> JsValue {
    let running = Rc::clone(running);
    let run = move |first: JsValue, second: JsValue| -> JsValue {
        let read = |value: &JsValue| loose(value, DEEPEST_VALUE);
        let first = read(&first);
        if !command.answers_later() {
            let second = read(&second);
            let reply = running.now(|viewer| viewer.run(command, &first, &second));
            return reply
                .flatten()
                .map_or(JsValue::UNDEFINED, |reply| to_js(&reply));
        }
        let promise: Promise = Promise::new(&mut |resolve: Function, _: Function| {
            let answer = Box::new(move |value: serde_json::Value| {
                // Resolving a promise does not throw.
                let _ = resolve.call1(&JsValue::UNDEFINED, &to_js(&value));
            });
            running.now(|viewer| viewer.run_later(command, &first, answer));
        });
        promise.into()
    };
    Closure::<dyn Fn(JsValue, JsValue) -> JsValue>::new(run).into_js_value()
}

/// Puts `window.__kngViewer` there, for the Artifacts view to call.
fn define_global(running: &Rc<Running>, window: &Window) {
    let commands = Object::new();
    for command in Command::ALL {
        // A new object takes every property.
        let _ = Reflect::set(&commands, &command.name().into(), &method(running, command));
    }
    let property = Object::new();
    // A new object takes every property, and a new page has none of this name.
    let _ = Reflect::set(&property, &"value".into(), &Object::freeze(&commands));
    let _ = Reflect::define_property(window, &VIEWER_GLOBAL.into(), &property);
}

/// Runs the viewer in this page.
pub fn start() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let running = Rc::new_cyclic(|running| Running {
        viewer: RefCell::new(Viewer::new(Browser::new(
            window.clone(),
            document,
            running.clone(),
        ))),
        held: RefCell::default(),
    });
    let canvas = running.viewer.borrow().page().by_id("canvas");
    let resized = Rc::clone(&running);
    let on_resize = function(move |_: JsValue| resized.soon(Box::new(Viewer::on_resized)));
    if let Ok(observer) = ResizeObserver::new(&on_resize) {
        observer.observe(&canvas);
    }
    listen_to_canvas(&running, &canvas);
    listen_to_window(&running, &window);
    define_global(&running, &window);
    running.now(Viewer::open_address);
}
