//! Keeps the window of a page where its box is, and under what the app shows over it.
//!
//! The rules are in [`page_cover`](crate::page_cover). Here the app's page is measured for them, and what they say is
//! done. The original has nothing like it, because its page is an element.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, all_in, target_node};
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{use_effect_after_children, use_effect_on};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    Element as WebElement, MutationObserver, MutationObserverInit, MutationRecord, Node,
};

use crate::app::BrowserApp;
use crate::page_cover::{Cover, CoverPlaces, CoverState, cover};
use crate::page_watch::{Change, Watch};
use crate::pane::in_page;
use crate::webview_types::{PageTint, PanePlace, Rect, Webview};

/// How long a pane has to stand still before its window comes back.
const SETTLE_MS: f64 = 150.0;
/// The pause between two pictures in Mark mode. The page scrolls and draws its outline there.
const PICTURE_PAUSE_MS: f64 = 30.0;
/// The page is asked in so many rows and columns what lies over it.
const GRID: u8 = 5;

/// What is too small for the grid to be sure to hit. Everything else that covers a pane is a dialog or a page of the
/// app, and those are large.
const FLOATS: &str =
    r#"[role="tooltip"], [role="menu"], [data-dismissable-layer], [data-toast-id]"#;
const WINDOW_FRAMES: &str = r#"[data-testid^="window-frame-"]"#;

/// A page that has a box in the app's page.
#[derive(Clone)]
pub struct PlacedPage {
    pub app: BrowserApp,
    pub webview: Rc<dyn Webview>,
    pub container: ElementRef,
    /// What belongs to the box and is over the page while it is there: the annotation bar.
    pub bar: ElementRef,
    /// The words that an agent drives.
    pub drive_label: ElementRef,
}

struct Parts {
    page: PlacedPage,
    state: Cell<CoverState>,
    /// The agent's words show.
    is_driving: Cell<bool>,
    /// The user ended the agent's turn on the page.
    is_stopped: Cell<bool>,
    picture: Live<Option<Rc<str>>>,
    /// The picture is on the screen, so the page can go.
    is_picture_up: Cell<bool>,
    /// The page has no picture to give.
    has_no_picture: Cell<bool>,
    wants_picture: Cell<bool>,
    is_asking: Cell<bool>,
    next_picture: RefCell<Option<Subscription>>,
    last_place: RefCell<Option<PanePlace>>,
    last_moved: Cell<Option<f64>>,
    last_corner: Cell<Option<Rect>>,
    watch: Cell<Watch>,
    last_places: RefCell<Option<CoverPlaces>>,
    frame: RefCell<Option<Frame>>,
    is_waiting: Cell<bool>,
    is_over: Cell<bool>,
}

#[derive(Clone)]
struct PagePlace(Rc<Parts>);

fn rect_of(element: &WebElement) -> Rect {
    let rect = element.get_bounding_client_rect();
    Rect::new(rect.left(), rect.top(), rect.width(), rect.height())
}

fn style_of(element: &WebElement, name: &str) -> Option<String> {
    let style = page::window()?.get_computed_style(element).ok()??;
    style.get_property_value(name).ok()
}

/// Whether the element or something around it is fully see-through. A window that is put away is.
fn is_unseen(element: &WebElement) -> bool {
    let mut next = Some(element.clone());
    while let Some(element) = next {
        if style_of(&element, "opacity").as_deref() == Some("0") {
            return true;
        }
        next = element.parent_element();
    }
    false
}

/// `visibility` goes down to what is inside, and `opacity` does not.
fn shows(element: &WebElement) -> bool {
    style_of(element, "visibility").as_deref() != Some("hidden") && !is_unseen(element)
}

fn layer_of(frame: &WebElement) -> i64 {
    style_of(frame, "z-index").map_or(0, |layer| layer.parse().unwrap_or(0))
}

/// The windows of the app that lie over the one the pane is in.
fn windows_over(body: &WebElement, container: &WebElement) -> Vec<WebElement> {
    let Some(own) = container.closest(WINDOW_FRAMES).ok().flatten() else {
        return Vec::new();
    };
    let own_layer = layer_of(&own);
    let mut frames = all_in(body, WINDOW_FRAMES);
    frames.retain(|frame| !frame.contains(Some(container)) && !own.contains(Some(frame)));
    frames.retain(|frame| layer_of(frame) > own_layer);
    frames
}

/// The largest thing around `hit` that lies over this point and does not hold the pane. For a dialog that is the dim
/// behind it.
fn whole_cover(hit: WebElement, container: &WebElement, (x, y): (f64, f64)) -> WebElement {
    let mut largest = hit.clone();
    let mut next = hit.parent_element();
    while let Some(element) = next.filter(|element| !element.contains(Some(container))) {
        let rect = rect_of(&element);
        let is_here = rect.left <= x && x <= rect.right && rect.top <= y && y <= rect.bottom;
        if is_here && style_of(&element, "pointer-events").as_deref() != Some("none") {
            largest = element.clone();
        }
        next = element.parent_element();
    }
    largest
}

/// What of the app lies over the page.
fn covers_over(container: &WebElement, area: &Rect) -> Vec<Rect> {
    let Some(document) = page::document() else {
        return Vec::new();
    };
    let Some(body) = document.body().map(WebElement::from) else {
        return Vec::new();
    };
    let mut covers = all_in(&body, FLOATS);
    covers.retain(|element| !element.contains(Some(container)));
    covers.extend(windows_over(&body, container));
    let steps = || (0..GRID).map(|step| (f64::from(step) + 0.5) / f64::from(GRID));
    for (across, down) in steps().flat_map(|across| steps().map(move |down| (across, down))) {
        let point = (
            area.left + area.width * across,
            area.top + area.height * down,
        );
        #[expect(clippy::cast_possible_truncation, reason = "a place on the screen")]
        let hit = document.element_from_point(point.0 as f32, point.1 as f32);
        let hit =
            hit.filter(|hit| !container.contains(Some(hit)) && !hit.contains(Some(container)));
        if let Some(hit) = hit {
            let whole = whole_cover(hit, container, point);
            if !covers.contains(&whole) {
                covers.push(whole);
            }
        }
    }
    covers.retain(|element| !is_unseen(element));
    covers.iter().map(rect_of).collect()
}

/// What a change of this node can do to the pane. A terminal writes all the time, and covers nothing.
fn change_of(changed: &Node, container: Option<&WebElement>, has_come: bool) -> Option<Change> {
    let element = changed.dyn_ref::<WebElement>().cloned();
    let element = element.or_else(|| changed.parent_element());
    if element.is_some_and(|element| matches!(element.closest(".xterm"), Ok(Some(_)))) {
        return None;
    }
    let is_around = container.is_none_or(|container| changed.contains(Some(container)));
    Some(match (is_around, has_come) {
        (true, _) => Change::Around,
        (false, true) => Change::Came,
        (false, false) => Change::Beside,
    })
}

impl PagePlace {
    fn new(page: PlacedPage) -> Self {
        Self(Rc::new(Parts {
            page,
            state: Cell::default(),
            is_driving: Cell::default(),
            is_stopped: Cell::default(),
            picture: Live::default(),
            is_picture_up: Cell::default(),
            has_no_picture: Cell::default(),
            wants_picture: Cell::default(),
            is_asking: Cell::default(),
            next_picture: RefCell::default(),
            last_place: RefCell::default(),
            last_moved: Cell::default(),
            last_corner: Cell::default(),
            watch: Cell::default(),
            last_places: RefCell::default(),
            frame: RefCell::default(),
            is_waiting: Cell::default(),
            is_over: Cell::default(),
        }))
    }

    /// Looks at the places in the next frames.
    fn look_soon(&self) {
        self.look_after(Change::Around);
    }

    fn look_after(&self, change: Change) {
        let mut watch = self.0.watch.get();
        if watch.note(change, page::now()) {
            self.wait_for_frame();
        }
        self.0.watch.set(watch);
    }

    fn wait_for_frame(&self) {
        if self.0.is_over.get() || self.0.is_waiting.replace(true) {
            return;
        }
        let place = self.clone();
        let frame = Frame::new(move || {
            place.0.is_waiting.set(false);
            place.look();
        });
        self.0.frame.replace(frame);
    }

    /// Whether the pane has just been somewhere else. A pane that only changes its size follows without a picture.
    fn is_moving(&self, now: Option<Rect>) -> bool {
        let before = self.0.last_corner.replace(now);
        if let (Some(before), Some(now)) = (before, now) {
            let has_moved = (before.left, before.top) != (now.left, now.top);
            if has_moved && (before.width, before.height) == (now.width, now.height) {
                self.0.last_moved.set(Some(page::now()));
            }
        }
        let is_moving = |moved: f64| page::now() - moved < SETTLE_MS;
        self.0.last_moved.get().is_some_and(is_moving)
    }

    fn measure(&self) -> CoverPlaces {
        let elements = &self.0.page;
        let Some(container) = in_page(&elements.container).filter(shows) else {
            return CoverPlaces::default();
        };
        let area = rect_of(&container);
        let label = in_page(&elements.drive_label).filter(|_| self.0.is_driving.get());
        let own = [in_page(&elements.bar), label];
        let CoverState {
            is_there,
            is_marking,
            ..
        } = self.0.state.get();
        CoverPlaces {
            page: Some(area),
            own: own.iter().flatten().map(rect_of).collect(),
            // Mark mode shows a picture whatever lies over the page, and this is the slow part of a look.
            others: if area.has_area() && is_there && !is_marking {
                covers_over(&container, &area)
            } else {
                Vec::new()
            },
        }
    }

    fn look(&self) {
        if self.0.is_over.get() {
            return;
        }
        let places = self.measure();
        let is_moving = self.is_moving(places.page);
        let state = CoverState {
            is_moving,
            ..self.0.state.get()
        };
        // A window that is kept out of sight keeps the size of its page, which an agent may still drive.
        let last = self.0.last_place.borrow().as_ref().map(|last| last.bounds);
        let bounds = places.page.filter(Rect::has_area).or(last);
        let bounds = bounds.unwrap_or_else(|| Rect::new(0.0, 0.0, 0.0, 0.0));
        let decided = cover(state, &places);
        self.0.wants_picture.set(decided == Cover::Picture);
        match decided {
            Cover::Nothing => {
                // No mouse reaches a page out of sight. One that takes no input would not take the keyboard either, and a
                // page may ask for that as soon as it has loaded.
                self.place(bounds, Vec::new(), false, true);
                self.drop_picture();
            }
            Cover::Page { cuts } => {
                self.place(bounds, cuts, true, !state.is_blocking);
                self.drop_picture();
            }
            Cover::Picture => {
                // The page stays until its picture is there. What is cut out of it stays cut out.
                let is_page_away = self.0.is_picture_up.get() || self.0.has_no_picture.get();
                let last = self.0.last_place.borrow().clone();
                let last = last.filter(|last| last.is_shown && !is_page_away);
                let is_shown = last.is_some();
                self.place(
                    bounds,
                    last.map(|last| last.cuts).unwrap_or_default(),
                    is_shown,
                    !is_shown,
                );
                if self.0.picture.get().0.is_none() && !self.0.has_no_picture.get() {
                    self.take_picture();
                }
            }
        }
        let is_unseen = places.page.is_none();
        let has_moved = self.0.last_places.borrow().as_ref() != Some(&places);
        self.0.last_places.replace(Some(places));
        let mut watch = self.0.watch.get();
        let is_watching = watch.looked(has_moved, is_unseen, page::now());
        self.0.watch.set(watch);
        if is_moving || is_watching {
            self.wait_for_frame();
        }
    }

    fn place(&self, bounds: Rect, cuts: Vec<Rect>, is_shown: bool, takes_input: bool) {
        let place = PanePlace {
            bounds,
            cuts,
            is_shown,
            takes_input,
            tint: PageTint::of_agent(self.0.is_driving.get(), self.0.is_stopped.get()),
        };
        let last = self.0.last_place.borrow().clone();
        // A window opens out of sight and with no size. It gets its size before it has something to show, because a page
        // measures itself while it loads, and one that is covered fits itself to its window too.
        if last.as_ref() == Some(&place) || (last.is_none() && !is_shown && !bounds.has_area()) {
            return;
        }
        self.0.page.webview.place(&place);
        self.0.last_place.replace(Some(place));
    }

    fn drop_picture(&self) {
        self.0.next_picture.replace(None);
        self.0.is_picture_up.set(false);
        self.0.has_no_picture.set(false);
        self.0.picture.set(|picture| picture.0 = None);
    }

    fn take_picture(&self) {
        if self.0.is_asking.replace(true) {
            return;
        }
        let answer = self.0.page.webview.still_picture();
        let place = self.clone();
        drop(self.0.page.app.start(async move {
            let picture = answer.await;
            place.0.is_asking.set(false);
            if place.0.is_over.get() || !place.0.wants_picture.get() {
                return;
            }
            // The last picture stays when there was one. Without one the page only goes away.
            let has_none = place.0.picture.get().0.is_none();
            let is_given_up = has_none && matches!(picture, Ok(None));
            if let Ok(Some(url)) = picture {
                place.0.picture.set(|picture| picture.0 = Some(url.into()));
            } else if has_none && !place.0.has_no_picture.replace(true) {
                place.look();
            }
            if is_given_up {
                return;
            }
            if place.0.state.get().is_marking {
                let takes = place.clone();
                let next = place.0.page.app.later(PICTURE_PAUSE_MS, move || {
                    if takes.0.wants_picture.get() {
                        takes.take_picture();
                    }
                });
                place.0.next_picture.replace(Some(next));
            }
        }));
    }

    fn picture_is_up(&self) {
        // Only the first one changes what shows. In Mark mode a new one comes every few frames.
        if !self.0.is_picture_up.replace(true) {
            self.look_soon();
        }
    }

    /// Looks whenever something of the app's page changes, until what comes back is dropped.
    fn follow(&self) -> Subscription {
        let place = self.clone();
        let changed = Closure::<dyn FnMut(js_sys::Array)>::new(move |records: js_sys::Array| {
            let container = in_page(&place.0.page.container);
            for record in records.iter() {
                let Ok(record) = record.dyn_into::<MutationRecord>() else {
                    continue;
                };
                let has_come = record.type_() == "childList";
                let change = record
                    .target()
                    .and_then(|target| change_of(&target, container.as_ref(), has_come));
                if let Some(change) = change {
                    place.look_after(change);
                }
            }
        });
        let observer = MutationObserver::new(changed.as_ref().unchecked_ref()).ok();
        if let (Some(observer), Some(body)) =
            (&observer, page::document().and_then(|page| page.body()))
        {
            let wanted = MutationObserverInit::new();
            wanted.set_child_list(true);
            wanted.set_subtree(true);
            wanted.set_attributes(true);
            let names = ["class", "style", "hidden", "open"].map(wasm_bindgen::JsValue::from_str);
            wanted.set_attribute_filter(&names.iter().collect::<js_sys::Array>());
            // Fails only for options that ask for nothing.
            let _ = observer.observe_with_options(&body, &wanted);
        }
        let mut listeners = Vec::new();
        if let Some(window) = page::window() {
            // A transition that waits before it begins says so when it does.
            for name in [
                "resize",
                "scroll",
                "transitionstart",
                "transitionend",
                "animationend",
            ] {
                let place = self.clone();
                listeners.push(Listener::capture(&window, name, move |event| {
                    let Some(target) = target_node(&event) else {
                        place.look_soon();
                        return;
                    };
                    let container = in_page(&place.0.page.container);
                    if let Some(change) = change_of(&target, container.as_ref(), false) {
                        place.look_after(change);
                    }
                }));
            }
        }
        self.look();
        self.look_soon();
        let place = self.clone();
        Subscription::new(move || {
            if let Some(observer) = observer {
                observer.disconnect();
            }
            drop((changed, listeners));
            place.0.is_over.set(true);
            place.0.frame.replace(None);
            place.0.next_picture.replace(None);
        })
    }
}

/// What the pane is now, for its page's window.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceInput {
    pub cover: CoverState,
    /// The words that an agent drives show.
    pub is_driving: bool,
    pub is_stopped: bool,
    /// What those words say, because their hole is as wide as they are.
    pub drive_reason: Option<String>,
}

/// The picture that stands in for a page while its window is away.
#[derive(Clone)]
pub struct PagePicture(PagePlace);

impl PartialEq for PagePicture {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0.0, &other.0.0)
    }
}

/// Keeps the page's window where its box is, for as long as the component lives.
pub fn use_page_place(page: impl FnOnce() -> PlacedPage, input: PlaceInput) -> PagePicture {
    let place = use_hook(|| PagePlace::new(page()));
    let follows = place.clone();
    use_effect_after_children((), move |()| follows.follow());
    let looks = place.clone();
    use_effect_on(input, move |input| {
        let was_marking = looks.0.state.replace(input.cover).is_marking;
        looks.0.is_driving.set(input.is_driving);
        looks.0.is_stopped.set(input.is_stopped);
        // At once: what the agent or Mark mode changes shows in this frame.
        looks.look();
        // A picture that stood there before Mark mode was taken once. From here on it follows the page.
        if input.cover.is_marking && !was_marking && looks.0.wants_picture.get() {
            looks.take_picture();
        }
        looks.look_soon();
    });
    PagePicture(place)
}

/// Draws nothing while the page itself shows.
#[component]
pub fn PagePictureView(picture: PagePicture) -> Element {
    let Some(shown) = use_live(&picture.0.0.picture) else {
        return VNode::empty();
    };
    let place = picture.0;
    rsx! {
        img {
            src: "{shown}",
            alt: "",
            "aria-hidden": "true",
            style: "position: absolute; inset: 0px; width: 100%; height: 100%; pointer-events: none;",
            onload: move |_| place.picture_is_up(),
        }
    }
}
