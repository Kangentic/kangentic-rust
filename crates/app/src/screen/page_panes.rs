//! The pages of the Browser panes and of the artifacts. The core has them, and the window's program draws them over
//! this page.
//!
//! What a page is asked for goes to the core. Only its place goes straight to the window's program, because it changes
//! with each frame of a drag.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures_util::future::ready;
use js_sys::{Date, Promise, Reflect};
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Number;
use kangentic_ui_browser::webview_types::{
    Answer, GuestImage, PanePlace, Rect, Webview, WebviewEvent, WebviewSetup, Webviews, WheelInput,
};
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_kit::link::{Core, tell_window};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores_board::screen::{Screens, ask};
use kangentic_ui_stores_board::{Running, Subscription};
use kangentic_window_api::messages::Push as _;
use kangentic_window_api::messages::browser::OnZoomChanged;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{future_to_promise, spawn_local};
use web_sys::{Element, HtmlElement, KeyboardEvent, MouseEvent};

use super::between::browser::webview_event;
use crate::pane_messages::{
    ActOnPane, CapturePane, LoadInPane, OnPane, OpenPane, OpenedPane, PageAct, PagePanePlace,
    PagePaneTint, PaneOwner, PaneStill, PaneTells, PixelRect, RunInPane, Wheel,
};

/// The mouse has left the app's page for a pane when it was at most this far from the pane.
const POINTER_REACH: f64 = 4.0;

/// The focus moves in the same turn as the key that moves it.
const ONE_KEY_MS: f64 = 100.0;

const NOT_READY: &str = "The WebView must be attached to the DOM and the dom-ready event emitted before this method \
                         can be called.";

/// What a page tells, by the names of the element's events.
type Hears = Rc<dyn Fn(&PaneTells)>;

/// Whoever hears something, by a number of its own.
type Listeners<T> = RefCell<Vec<(u64, T)>>;

/// What the Tab key stops at.
const TAB_STOPS: &str = "a[href], button, input, select, textarea, summary, iframe, webview, [tabindex], \
                         [contenteditable]:not([contenteditable=\"false\"])";

/// Gives the keyboard to the control beside a pane in the app's page, or to the one at the other end after the last.
fn focus_beside(pane: &Element, backward: bool) {
    let Some(document) = page::document() else {
        return;
    };
    let Some(stops) = document.query_selector_all(TAB_STOPS).ok() else {
        return;
    };
    let stops: Vec<Element> = (0..stops.length())
        .filter_map(|at| stops.get(at)?.dyn_into().ok())
        .collect();
    let Some(at) = stops.iter().position(|stop| stop == pane) else {
        return;
    };
    let (before, from_pane) = stops.split_at(at);
    let after = from_pane.get(1..).unwrap_or_default();
    let takes = |stop: &&Element| takes_tab(stop);
    let next = if backward {
        before.iter().rev().chain(after.iter().rev()).find(takes)
    } else {
        after.iter().chain(before).find(takes)
    };
    if let Some(next) = next {
        page::focus(next);
    }
}

fn takes_tab(element: &Element) -> bool {
    let Some(control) = element.dyn_ref::<HtmlElement>() else {
        return false;
    };
    let is_off = element
        .matches(":disabled, [inert], [inert] *")
        .unwrap_or(true);
    let is_seen = page::window()
        .and_then(|window| window.get_computed_style(element).ok().flatten())
        .and_then(|style| style.get_property_value("visibility").ok())
        .is_some_and(|visibility| visibility == "visible");
    !is_off && control.tab_index() >= 0 && is_seen && element.get_client_rects().length() > 0
}

/// Opens pages.
#[derive(Clone)]
pub struct PagePanes {
    pub core: Core,
    pub pushes: Rc<dyn Pushes>,
}

/// One page.
pub struct PagePane {
    this: Weak<Self>,
    app: PagePanes,
    screens: Screens,
    setup: WebviewSetup,
    hears_frames: bool,
    /// What this page calls it. It gets a new one when the browser under it has to be started again.
    key: Cell<u64>,
    opened: Cell<Option<OpenedPane>>,
    /// What came before the core's answer, which has the page's number.
    early: RefCell<Vec<OnPane>>,
    last: RefCell<Option<OnPane>>,
    is_ready: Cell<bool>,
    /// The whole browser under it ended. The original's page stays in that case, and loads again on demand.
    has_lost_browser: Cell<bool>,
    is_crashed: Cell<bool>,
    is_closed: Cell<bool>,
    zoom: Cell<Option<f64>>,
    place: RefCell<Option<PanePlace>>,
    /// The place the window's program has yet to hear.
    next_place: Cell<Option<PagePanePlace>>,
    is_placing: Cell<bool>,
    is_pointer_over: Cell<bool>,
    hears: Listeners<Hears>,
    hears_pointer: Listeners<Rc<dyn Fn(bool)>>,
    next_listener: Cell<u64>,
    element: RefCell<Option<Element>>,
    keeps: RefCell<Vec<Box<dyn std::any::Any>>>,
}

fn not_ready<T: 'static>() -> Answer<T> {
    Box::pin(ready(Err(CaughtError {
        name: Some("Error".to_owned()),
        message: NOT_READY.to_owned(),
        ..CaughtError::default()
    })))
}

fn is_number(number: Number, id: i64) -> bool {
    number == Number::from(id)
}

/// No two are the same, also after this page was loaded again: the core may still have the panes from before.
fn new_key() -> u64 {
    /// No more panes than this open in one millisecond.
    const IN_ONE_MS: f64 = 1000.0;
    let some = (js_sys::Math::random() * IN_ONE_MS).floor();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is far below 2^53 and not negative"
    )]
    let key = (Date::now() * IN_ONE_MS + some) as u64;
    key
}

fn pixels(length: f64) -> i32 {
    #[expect(clippy::cast_possible_truncation, reason = "a place on the screen")]
    let pixels = length.round() as i32;
    pixels
}

/// In the pixels of the glass. Edges are rounded and not lengths, so two that touch still do.
fn on_the_glass(rect: &Rect, corner: (f64, f64), scale: f64) -> PixelRect {
    let edge = |length: f64| pixels(length * scale);
    let (x, y) = (
        edge(rect.left) - edge(corner.0),
        edge(rect.top) - edge(corner.1),
    );
    PixelRect {
        x,
        y,
        width: edge(rect.right) - edge(rect.left),
        height: edge(rect.bottom) - edge(rect.top),
    }
}

fn place_on_the_glass(place: &PanePlace) -> PagePanePlace {
    let scale = page::window().map_or(1.0, |window| window.device_pixel_ratio());
    let corner = (place.bounds.left, place.bounds.top);
    PagePanePlace {
        bounds: on_the_glass(&place.bounds, (0.0, 0.0), scale),
        cuts: place
            .cuts
            .iter()
            .map(|cut| on_the_glass(cut, corner, scale))
            .collect(),
        is_shown: place.is_shown,
        takes_input: place.takes_input,
        tint: PagePaneTint {
            color: place.tint.color,
            opacity: place.tint.opacity,
            fade_ms: place.tint.fade_ms,
        },
    }
}

fn is_in(rect: &Rect, (x, y): (f64, f64), reach: f64) -> bool {
    rect.left - reach <= x
        && x <= rect.right + reach
        && rect.top - reach <= y
        && y <= rect.bottom + reach
}

fn js_error(error: &CaughtError) -> JsValue {
    let made = js_sys::Error::new(&error.message);
    if let Some(name) = &error.name {
        made.set_name(name);
    }
    made.into()
}

impl PagePanes {
    /// With `hears_frames` it tells what the frames inside it do, which costs a line to the page.
    pub fn open_page(&self, setup: WebviewSetup, hears_frames: bool) -> Rc<PagePane> {
        let pane = Rc::new_cyclic(|this| PagePane {
            this: Weak::clone(this),
            app: self.clone(),
            screens: Screens::here(),
            setup,
            hears_frames,
            key: Cell::default(),
            opened: Cell::default(),
            early: RefCell::default(),
            last: RefCell::default(),
            is_ready: Cell::default(),
            has_lost_browser: Cell::default(),
            is_crashed: Cell::default(),
            is_closed: Cell::default(),
            zoom: Cell::default(),
            place: RefCell::default(),
            next_place: Cell::default(),
            is_placing: Cell::default(),
            is_pointer_over: Cell::default(),
            hears: RefCell::default(),
            hears_pointer: RefCell::default(),
            next_listener: Cell::default(),
            element: RefCell::default(),
            keeps: RefCell::default(),
        });
        let this = Rc::downgrade(&pane);
        let told = self.pushes.hear(
            OnPane::CHANNEL,
            Box::new(move |push| {
                let Some(pane) = this.upgrade() else { return };
                match serde_json::from_value::<OnPane>(push) {
                    Ok(told) if told.key == pane.key.get() => pane.told(told),
                    Ok(_) => {}
                    Err(error) => tracing::error!(%error, "what a pane told could not be read"),
                }
            }),
        );
        pane.keep(told);
        let this = Rc::downgrade(&pane);
        let zoomed = self.pushes.hear(
            OnZoomChanged::CHANNEL,
            Box::new(move |push| {
                let Some(pane) = this.upgrade() else { return };
                match serde_json::from_value::<OnZoomChanged>(push) {
                    Ok(changed)
                        if pane
                            .id()
                            .is_some_and(|id| is_number(changed.web_contents_id, id)) =>
                    {
                        pane.zoom.set(Some(changed.factor.get()));
                    }
                    Ok(_) => {}
                    Err(error) => tracing::error!(%error, "a pane's zoom could not be read"),
                }
            }),
        );
        pane.keep(zoomed);
        pane.follow_pointer();
        pane.start(pane.setup.src.clone());
        pane
    }
}

impl Webviews for PagePanes {
    fn open(&self, setup: WebviewSetup) -> Rc<dyn Webview> {
        self.open_page(setup, false)
    }
}

impl PagePane {
    fn keep(&self, kept: impl std::any::Any) {
        self.keeps.borrow_mut().push(Box::new(kept));
    }

    fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.app.core, spawn_local, message)
    }

    fn act(&self, act: PageAct) {
        if self.opened.get().is_some() {
            let key = self.key.get();
            drop(self.ask(ActOnPane { key, act }));
        }
    }

    /// Opens the page in the core, at this address.
    fn start(&self, src: String) {
        let key = new_key();
        self.key.set(key);
        self.opened.set(None);
        self.is_ready.set(false);
        self.has_lost_browser.set(false);
        self.early.take();
        let opening = self.ask(OpenPane {
            key,
            src,
            partition: self.setup.partition.clone(),
            allows_popups: self.setup.allows_popups,
            hears_frames: self.hears_frames,
            owner: self
                .setup
                .owner
                .clone()
                .map(|(project_id, key)| PaneOwner { project_id, key }),
            loads_src: self.setup.loads_src,
        });
        let this = Weak::clone(&self.this);
        let core = self.app.core.clone();
        spawn_local(async move {
            let opened = opening.await;
            let pane = this.upgrade().filter(|pane| !pane.is_closed.get());
            match (opened, pane) {
                (Ok(opened), Some(pane)) if pane.key.get() == key => pane.is_open(opened),
                // It was closed while the core made it.
                (Ok(_), _) => {
                    let act = PageAct::Close;
                    drop(ask(&core, spawn_local, ActOnPane { key, act }));
                }
                (Err(error), _) => tracing::error!(?error, "a page could not be opened"),
            }
        });
    }

    fn is_open(&self, opened: OpenedPane) {
        self.opened.set(Some(opened));
        if opened.zoom.is_some() {
            self.zoom.set(opened.zoom);
        }
        self.name_element();
        self.send_place();
        for told in self.early.take() {
            self.told(told);
        }
    }

    /// `getWebContentsId()` for whoever measures the page from outside.
    fn name_element(&self) {
        if let (Some(element), Some(opened)) = (&*self.element.borrow(), self.opened.get()) {
            // Fails only for a name that no attribute can have.
            let _ = element.set_attribute("data-guest", &opened.guest.to_string());
        }
    }

    /// The page is the control of the app that has the keyboard, as the original's element is while its page has it.
    /// Dictation finds the page by that.
    fn is_focused(&self) {
        let element = self.element.borrow().clone();
        if let Some(element) = element
            && page::focused().as_ref() != Some(&element)
        {
            page::focus(&element);
        }
    }

    /// The Tab key stops at the page as at the original's element, and goes into it.
    fn follow_tab(&self, element: &Element) {
        let Some(control) = element.dyn_ref::<HtmlElement>() else {
            return;
        };
        control.set_tab_index(0);
        // The page lies over it, and has marks of its own.
        // Fails only for a name that no style has.
        let _ = control.style().set_property("outline", "none");
        let Some(document) = page::document() else {
            return;
        };
        // Only the key goes in. The app takes the keyboard from a page for an agent, and the focus is still here then.
        let tab = Rc::new(Cell::new(None));
        let is_tab = Rc::clone(&tab);
        let pressed = Listener::capture(&document, "keydown", move |event| {
            let key = event
                .dyn_ref::<KeyboardEvent>()
                .filter(|key| key.key() == "Tab");
            is_tab.set(key.map(|key| (key.shift_key(), key.time_stamp())));
        });
        let this = Weak::clone(&self.this);
        let focused = Listener::bubble(element, "focus", move |event| {
            let Some((backward, pressed_at)) = tab.take() else {
                return;
            };
            if event.time_stamp() - pressed_at < ONE_KEY_MS
                && let Some(pane) = this.upgrade()
            {
                pane.act(PageAct::TabInto { backward });
            }
        });
        self.keep((pressed, focused));
    }

    fn told(&self, told: OnPane) {
        if self.is_closed.get() {
            return;
        }
        if self.opened.get().is_none() {
            self.early.borrow_mut().push(told);
            return;
        }
        let event = told.event.clone();
        self.last.replace(Some(told));
        match &event {
            PaneTells::DomReady => {
                self.is_crashed.set(false);
                // Only a new page has to hear it. One that goes somewhere else keeps its zoom, and an agent can have
                // changed that.
                if !self.is_ready.replace(true)
                    && let Some(factor) = self.zoom.get()
                {
                    self.act(PageAct::Zoom(factor));
                }
            }
            PaneTells::RenderProcessGone { .. } => self.is_crashed.set(true),
            PaneTells::Focus => self.is_focused(),
            PaneTells::TabbedOut { backward } => {
                let element = self.element.borrow().clone();
                if let Some(element) = element {
                    focus_beside(&element, *backward);
                }
            }
            PaneTells::Destroyed if self.is_crashed.get() => {
                self.has_lost_browser.set(true);
                return;
            }
            _ => {}
        }
        let _screens = self.screens.enter();
        // One of them may take itself or another away.
        let hears: Vec<_> = self
            .hears
            .borrow()
            .iter()
            .map(|(_, hear)| Rc::clone(hear))
            .collect();
        for hear in hears {
            hear(&event);
        }
    }

    pub fn hear_all(&self, listener: Hears) -> Subscription {
        let id = self.new_listener();
        self.hears.borrow_mut().push((id, listener));
        let this = Weak::clone(&self.this);
        Subscription::new(move || {
            if let Some(pane) = this.upgrade() {
                pane.hears
                    .borrow_mut()
                    .retain(|(listener, _)| *listener != id);
            }
        })
    }

    fn hear_pointer(&self, listener: Rc<dyn Fn(bool)>) -> Subscription {
        let id = self.new_listener();
        self.hears_pointer.borrow_mut().push((id, listener));
        let this = Weak::clone(&self.this);
        Subscription::new(move || {
            if let Some(pane) = this.upgrade() {
                pane.hears_pointer
                    .borrow_mut()
                    .retain(|(listener, _)| *listener != id);
            }
        })
    }

    fn new_listener(&self) -> u64 {
        self.next_listener.set(self.next_listener.get() + 1);
        self.next_listener.get()
    }

    // The mouse.

    /// This page hears nothing of a mouse that is over a pane. It hears that the mouse leaves, and where.
    fn follow_pointer(&self) {
        let Some(document) = page::document() else {
            return;
        };
        let this = Weak::clone(&self.this);
        self.keep(Listener::capture(&document, "mouseout", move |event| {
            let Some(event) = event.dyn_ref::<MouseEvent>() else {
                return;
            };
            let point = (f64::from(event.client_x()), f64::from(event.client_y()));
            if let Some(pane) = this.upgrade()
                && event.related_target().is_none()
                && pane.takes_pointer_at(point)
            {
                pane.set_pointer_over(true);
            }
        }));
        let this = Weak::clone(&self.this);
        self.keep(Listener::capture(&document, "mouseover", move |_| {
            if let Some(pane) = this.upgrade() {
                pane.set_pointer_over(false);
            }
        }));
    }

    fn takes_pointer_at(&self, point: (f64, f64)) -> bool {
        self.place.borrow().as_ref().is_some_and(|place| {
            place.is_shown
                && place.takes_input
                && is_in(&place.bounds, point, POINTER_REACH)
                && !place.cuts.iter().any(|cut| is_in(cut, point, 0.0))
        })
    }

    fn set_pointer_over(&self, is_over: bool) {
        if self.is_pointer_over.replace(is_over) == is_over {
            return;
        }
        let _screens = self.screens.enter();
        let hears: Vec<_> = self
            .hears_pointer
            .borrow()
            .iter()
            .map(|(_, hear)| Rc::clone(hear))
            .collect();
        for hear in hears {
            hear(is_over);
        }
    }

    // The place.

    fn send_place(&self) {
        let place = self.place.borrow().as_ref().map(place_on_the_glass);
        self.next_place.set(place);
        if self.is_placing.get() {
            return;
        }
        let Some(pane) = self.opened.get().and_then(|opened| opened.pane) else {
            return;
        };
        self.is_placing.set(true);
        let this = Weak::clone(&self.this);
        // Two calls to the window can overtake each other, so there is one at a time. Of the places that come
        // meanwhile only the last counts.
        spawn_local(async move {
            while let Some(place) = this.upgrade().and_then(|pane| pane.next_place.take()) {
                let given = [("pane", json!(pane)), ("place", json!(place))];
                if let Err(error) = tell_window("pane_place", &given).await {
                    tracing::error!(%error, "a pane could not be placed");
                }
            }
            if let Some(pane) = this.upgrade() {
                pane.is_placing.set(false);
            }
        });
    }

    // What the views ask.

    /// Whether the page can be asked. Before `dom-ready` the original's methods throw.
    fn answers(&self) -> bool {
        self.is_ready.get() && self.opened.get().is_some() && !self.is_closed.get()
    }

    /// A page whose browser is gone gets a new one. It has a new number then.
    fn start_again(&self, url: Option<String>) -> bool {
        if !self.has_lost_browser.get() || self.is_closed.get() {
            return false;
        }
        let url = url.or_else(|| self.address()).filter(|url| !url.is_empty());
        self.start(url.unwrap_or_else(|| self.setup.src.clone()));
        true
    }

    fn address(&self) -> Option<String> {
        self.last.borrow().as_ref()?.url.clone()
    }

    pub fn focus_page(&self) {
        self.act(PageAct::Focus);
    }

    #[expect(clippy::unused_self, reason = "the page that is an element asks it")]
    pub const fn is_own_window(&self) -> bool {
        true
    }

    pub fn id(&self) -> Option<i64> {
        self.opened.get().map(|opened| opened.guest.into())
    }

    fn run(&self, script: &str) -> Answer<Value> {
        if !self.answers() {
            return not_ready();
        }
        let key = self.key.get();
        let script = script.to_owned();
        Box::pin(self.ask(RunInPane { key, script }))
    }
}

/// Gives the element a method of Electron's that code outside the pane calls on it.
fn give_method(element: &Element, name: &str, method: &JsValue) {
    // An element that is there takes any new name.
    let _ = Reflect::set(element, &name.into(), method);
}

impl Webview for PagePane {
    fn load_url(&self, url: &str) -> Answer<()> {
        let url = url.to_owned();
        if self.start_again(Some(url.clone())) {
            return Box::pin(ready(Ok(())));
        }
        if !self.answers() {
            return not_ready();
        }
        let key = self.key.get();
        Box::pin(self.ask(LoadInPane { key, url }))
    }

    fn reload(&self) {
        if !self.start_again(None) {
            self.act(PageAct::Reload);
        }
    }

    fn go_back(&self) {
        self.act(PageAct::Back);
    }

    fn go_forward(&self) {
        self.act(PageAct::Forward);
    }

    fn can_go_back(&self) -> bool {
        self.last
            .borrow()
            .as_ref()
            .is_some_and(|last| last.can_go_back)
    }

    fn can_go_forward(&self) -> bool {
        self.last
            .borrow()
            .as_ref()
            .is_some_and(|last| last.can_go_forward)
    }

    fn url(&self) -> Option<String> {
        self.address().filter(|_| self.answers())
    }

    fn web_contents_id(&self) -> Option<i64> {
        self.id().filter(|_| self.answers())
    }

    fn capture_page(&self) -> Answer<GuestImage> {
        if !self.answers() {
            return not_ready();
        }
        let asked = self.ask(CapturePane {
            key: self.key.get(),
        });
        Box::pin(async move {
            asked.await.map(|image| GuestImage {
                data_url: image.data_url,
                width: image.width,
                height: image.height,
            })
        })
    }

    fn still_picture(&self) -> Answer<Option<String>> {
        if !self.answers() {
            return Box::pin(ready(Ok(None)));
        }
        Box::pin(self.ask(PaneStill {
            key: self.key.get(),
        }))
    }

    fn run_script(&self, script: &str) -> Answer<Value> {
        self.run(script)
    }

    fn send_wheel(&self, input: WheelInput) {
        self.act(PageAct::Wheel(Wheel {
            x: input.x,
            y: input.y,
            // Up is more for Electron, and down is more for the browser.
            delta_x: -input.delta_x,
            delta_y: -input.delta_y,
            shift: input.shift,
        }));
    }

    fn set_zoom_factor(&self, factor: f64) -> bool {
        if self.web_contents_id().is_none() {
            return false;
        }
        self.zoom.set(Some(factor));
        self.act(PageAct::Zoom(factor));
        true
    }

    fn hear(&self, listener: Rc<dyn Fn(&WebviewEvent)>) -> Subscription {
        let of_page = Rc::clone(&listener);
        let page = self.hear_all(Rc::new(move |told| {
            if let Some(event) = webview_event(told) {
                of_page(&event);
            }
        }));
        let pointer = self.hear_pointer(Rc::new(move |is_over| {
            listener(&WebviewEvent::PointerOver(is_over));
        }));
        Subscription::new(move || drop((page, pointer)))
    }

    fn attach(&self, element: &Element) {
        self.element.replace(Some(element.clone()));
        self.name_element();
        self.follow_tab(element);
        // Dictation finds the pane that has the focus by its element, and writes into the page through it.
        let this = Weak::clone(&self.this);
        let runs = Closure::<dyn FnMut(String) -> Promise>::new(move |script: String| {
            let answer = this
                .upgrade()
                .map_or_else(not_ready, |pane| pane.run(&script));
            future_to_promise(async move {
                let answer = answer.await.map_err(|error| js_error(&error))?;
                js_sys::JSON::parse(&answer.to_string())
            })
        });
        give_method(element, "executeJavaScript", runs.as_ref());
        let this = Weak::clone(&self.this);
        let zooms = Closure::<dyn FnMut() -> f64>::new(move || {
            let zoom = this.upgrade().and_then(|pane| pane.zoom.get());
            zoom.unwrap_or(1.0)
        });
        give_method(element, "getZoomFactor", zooms.as_ref());
        self.keep((runs, zooms));
    }

    fn place(&self, place: &PanePlace) {
        self.place.replace(Some(place.clone()));
        self.send_place();
    }

    fn close(&self) {
        if self.is_closed.replace(true) {
            return;
        }
        self.act(PageAct::Close);
        self.hears.take();
        self.hears_pointer.take();
        self.keeps.take();
    }
}
