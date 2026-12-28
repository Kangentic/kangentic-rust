//! What a press, a finger, the wheel and the arrow keys do to the canvas.
//!
//! A press on a card moves the card, one on the canvas moves the canvas, and one on a port draws a link. While a
//! card or the canvas is held, nothing else in the window hears the pointer, as in the original.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::{ReadableExt, WritableExt};
use kangentic_page::page::{self, Frame, Listener, Timeout};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element as WebElement, EventTarget, MouseEvent, TouchEvent, TouchList, WheelEvent};

use super::geometry::{
    HandleBounds, HandleType, MAX_ZOOM, MIN_ZOOM, Point, Side, Size, Viewport, Wheel, auto_pan,
    closest_handle,
};
use super::state::{Connection, Flow, PortName};

/// How far a pointer goes before a link is drawn.
const LINK_THRESHOLD_PX: f64 = 1.0;
const ARROW_KEY_STEP: f64 = 5.0;
/// With Shift.
const LARGE_STEP_FACTOR: f64 = 4.0;

/// The mouse or a finger on the canvas, and what of the canvas is under it.
struct Grip {
    /// `None` is the mouse.
    finger: Option<i32>,
    pointer: Point,
    held: Point,
}

/// The canvas under the mouse or under fingers.
pub(super) struct CanvasHold {
    /// One, or two fingers. A finger that also holds a card stays here when it is lifted, as in the original.
    grips: Vec<Grip>,
    /// The first pointer when this began, and where it was.
    first: Option<i32>,
    start: Point,
    /// Whether the canvas moves. It does not before the pointer has gone some way.
    is_moving: bool,
    _listeners: Vec<Listener>,
}

/// A card under the mouse or under fingers.
pub(super) struct CardHold {
    key: Rc<str>,
    element: WebElement,
    /// Who holds it. `None` is the mouse.
    by: Vec<Option<i32>>,
    area: Area,
    is_moving: bool,
    is_aborted: bool,
    has_moved: bool,
    /// The pointer in the canvas, on the screen. It says how fast the canvas moves along.
    pointer: Point,
    start: Point,
    /// The pointer on the canvas.
    last: Point,
    /// From the corner of the card to the pointer.
    grip: Point,
    position: Point,
    is_auto_panning: bool,
    auto_pan: Option<Frame>,
    _listeners: Vec<Listener>,
}

pub(super) struct LinkHold {
    key: Rc<str>,
    handle: HandleBounds,
    /// Where the line starts on the canvas. It stays there when the card is gone.
    from_point: Point,
    area: Area,
    start: Point,
    is_drawn: bool,
    pointer: Point,
    is_auto_panning: bool,
    auto_pan: Option<Frame>,
    /// The card a release now links with.
    target: Option<Rc<str>>,
    _listeners: Vec<Listener>,
}

/// Takes the click that follows a drag away from everybody.
pub(super) struct SwallowedClick {
    _listener: Option<Listener>,
    _end: Option<Timeout>,
}

/// Where the canvas is in the window.
#[derive(Debug, Clone, Copy)]
struct Area {
    left: f64,
    top: f64,
    size: Size,
}

impl Area {
    fn of(element: &WebElement) -> Self {
        let rect = element.get_bounding_client_rect();
        Self {
            left: rect.left(),
            top: rect.top(),
            size: Size {
                width: rect.width(),
                height: rect.height(),
            },
        }
    }

    fn inside(self, client: Point) -> Point {
        Point {
            x: client.x - self.left,
            y: client.y - self.top,
        }
    }
}

fn distance(from: Point, to: Point) -> f64 {
    (to.x - from.x).hypot(to.y - from.y)
}

/// Multiplied out as in the original, whose zoom is the root of two of these. Another way gives another last digit.
#[expect(
    clippy::suboptimal_flops,
    reason = "it has to round as the original does"
)]
fn squared_distance(from: Point, to: Point) -> f64 {
    let (x, y) = (to.x - from.x, to.y - from.y);
    x * x + y * y
}

/// Nobody else hears it, and the browser does nothing with it.
fn silence(event: &web_sys::Event) {
    event.prevent_default();
    event.stop_immediate_propagation();
}

fn target_of(event: &web_sys::Event) -> Option<WebElement> {
    event.target()?.dyn_into().ok()
}

fn closest(element: &WebElement, selector: &str) -> Option<WebElement> {
    element.closest(selector).ok().flatten()
}

fn is_in(element: &WebElement, selector: &str) -> bool {
    closest(element, selector).is_some()
}

/// Where a mouse event or a finger is in the window. It can be between two pixels, which `web_sys` leaves out.
pub(super) fn client_point(source: &JsValue) -> Point {
    let read = |name: &str| {
        let place = js_sys::Reflect::get(source, &JsValue::from(name)).ok();
        place.and_then(|place| place.as_f64()).unwrap_or_default()
    };
    Point {
        x: read("clientX"),
        y: read("clientY"),
    }
}

fn touches(list: &TouchList) -> Vec<(Option<i32>, Point)> {
    let touches = (0..list.length()).filter_map(|index| list.get(index));
    touches
        .map(|touch| (Some(touch.identifier()), client_point(&touch)))
        .collect()
}

/// The pointers that changed, by their finger. The mouse is `None`.
fn pointers_of(event: &web_sys::Event) -> Vec<(Option<i32>, Point)> {
    match event.dyn_ref::<TouchEvent>() {
        Some(event) => touches(&event.changed_touches()),
        None => mouse_of(event),
    }
}

/// The mouse, or every finger on the screen, on the canvas or not.
fn pointers_down(event: &web_sys::Event) -> Vec<(Option<i32>, Point)> {
    match event.dyn_ref::<TouchEvent>() {
        Some(event) => touches(&event.touches()),
        None => mouse_of(event),
    }
}

fn mouse_of(event: &web_sys::Event) -> Vec<(Option<i32>, Point)> {
    let mouse = event.dyn_ref::<MouseEvent>();
    mouse
        .map(|event| (None, client_point(event)))
        .into_iter()
        .collect()
}

/// Where the library takes the pointer to be: the mouse, or the first finger on the screen, whichever moved.
fn first_pointer(event: &web_sys::Event) -> Option<Point> {
    pointers_down(event).first().map(|(_, client)| *client)
}

fn is_touch(event: &web_sys::Event) -> bool {
    event.dyn_ref::<TouchEvent>().is_some()
}

fn fingers_down(event: &web_sys::Event) -> u32 {
    event
        .dyn_ref::<TouchEvent>()
        .map_or(0, |event| event.touches().length())
}

/// Whether this computer has a touch screen. Without one the library does not listen to fingers.
pub(super) fn has_touch_screen() -> bool {
    let Some(window) = page::window() else {
        return false;
    };
    let hears_touches = || {
        let root = page::document().and_then(|document| document.document_element());
        root.is_some_and(|root| {
            js_sys::Reflect::has(&root, &JsValue::from("ontouchstart")) == Ok(true)
        })
    };
    window.navigator().max_touch_points() > 0 || hears_touches()
}

fn is_mac_by(read: impl Fn(&web_sys::Navigator) -> Option<String>) -> bool {
    let navigator = page::window().map(|window| window.navigator());
    let text = navigator.as_ref().and_then(read).unwrap_or_default();
    text.to_ascii_lowercase().contains("mac")
}

impl<Data: Clone + PartialEq + 'static> Flow<Data> {
    /// Hears the mouse until it is let go, before anybody else in the window does.
    fn mouse_listeners(
        &self,
        moved: impl Fn(&Self, &web_sys::Event) + 'static,
        released: impl Fn(&Self, &web_sys::Event) + 'static,
    ) -> Vec<Listener> {
        let Some(window) = page::window() else {
            return Vec::new();
        };
        let quiet = |name| Listener::capture(&window, name, |event| silence(&event));
        let (to_move, to_release) = (self.clone(), self.clone());
        vec![
            Listener::capture(&window, "mousemove", move |event| moved(&to_move, &event)),
            Listener::capture(&window, "mouseup", move |event| {
                released(&to_release, &event)
            }),
            quiet("dragstart"),
            quiet("selectstart"),
        ]
    }

    /// Hears the fingers that came down on `target`, wherever they are now.
    fn finger_listeners(
        &self,
        target: &EventTarget,
        moved: impl Fn(&Self, &web_sys::Event) + 'static,
        released: impl Fn(&Self, &web_sys::Event) + 'static,
    ) -> Vec<Listener> {
        let released = Rc::new(released);
        let release = |name: &'static str| {
            let (this, released) = (self.clone(), Rc::clone(&released));
            Listener::bubble(target, name, move |event| released(&this, &event))
        };
        let this = self.clone();
        vec![
            Listener::bubble(target, "touchmove", move |event| moved(&this, &event)),
            release("touchend"),
            release("touchcancel"),
        ]
    }

    /// The browser makes up a press of the mouse after a tap. What was tapped does not take it.
    fn is_after_touch(&self, event: &web_sys::Event, card: Option<&str>) -> bool {
        !is_touch(event) && self.touches_ended.is_recent(card, page::now())
    }

    fn swallow_next_click(&self) {
        let Some(window) = page::window() else {
            return;
        };
        let this = self.clone();
        let end = Timeout::new(0, move || {
            let over = this.swallowed_click.take();
            drop(over);
        });
        self.swallowed_click.replace(Some(SwallowedClick {
            _listener: Some(Listener::capture(&window, "click", |event| silence(&event))),
            _end: end,
        }));
    }

    fn pan_by(&self, movement: Point) {
        let viewport = self.viewport();
        self.place(Viewport {
            x: viewport.x + movement.x,
            y: viewport.y + movement.y,
            zoom: viewport.zoom,
        });
    }

    /// A press on the canvas or on something in it.
    pub(super) fn press(&self, event: &web_sys::Event, is_space_held: bool) {
        let (Some(target), Some(renderer)) = (target_of(event), self.renderer.get()) else {
            return;
        };
        let mouse = event.dyn_ref::<MouseEvent>();
        let button = mouse.map_or(0, MouseEvent::button);
        let is_ctrl = mouse.map_or_else(
            || {
                event
                    .dyn_ref::<TouchEvent>()
                    .is_some_and(TouchEvent::ctrl_key)
            },
            MouseEvent::ctrl_key,
        );
        let card = closest(&target, ".react-flow__node");

        if button == 0
            && let Some(card) = card.as_ref().filter(|_| !is_in(&target, ".nodrag"))
            && let Some(key) = card.get_attribute("data-id")
            && self.peek_node(&key).is_some_and(|node| node.draggable)
            && !self.is_after_touch(event, Some(&key))
        {
            self.hold_card(event, card, &key);
            return;
        }

        let is_middle_on_card =
            button == 1 && (card.is_some() || is_in(&target, ".react-flow__edge"));
        let moves_canvas = is_middle_on_card
            || (self.connection.peek().is_none()
                && !is_in(&target, ".nopan")
                && (!is_ctrl || is_space_held)
                && button <= 1);
        if moves_canvas && !self.is_after_touch(event, None) {
            self.hold_canvas(event, &renderer);
            return;
        }

        let port = closest(&target, ".react-flow__handle.connectablestart").filter(|_| button == 0);
        if let Some(key) = port.and_then(|port| port.get_attribute("data-nodeid")) {
            self.hold_link(event, &key);
        }
    }

    // The canvas.

    fn hold_canvas(&self, event: &web_sys::Event, renderer: &WebElement) {
        event.stop_immediate_propagation();
        let (area, viewport) = (Area::of(renderer), self.viewport());
        let down = pointers_down(event);
        // Fingers that all came down now, or the mouse, begin anew.
        let is_new = !is_touch(event) || pointers_of(event).len() == down.len();
        let before = if is_new {
            self.canvas_hold.take()
        } else {
            None
        };
        drop(before);
        let is_first = self.canvas_hold.borrow().is_none();
        if is_first {
            let Some((first, start)) = down.first().copied() else {
                return;
            };
            self.stop_gliding();
            let listeners = if first.is_none() {
                self.mouse_listeners(Self::move_canvas, Self::release_canvas)
            } else {
                // The canvas always hears the fingers on it.
                Vec::new()
            };
            self.canvas_hold.replace(Some(CanvasHold {
                grips: Vec::new(),
                first,
                start,
                is_moving: false,
                _listeners: listeners,
            }));
        }
        if let Some(hold) = self.canvas_hold.borrow_mut().as_mut() {
            // Every finger on the screen counts, also one that holds a card. A third does nothing.
            for (finger, client) in down {
                let is_known = hold.grips.iter().any(|grip| grip.finger == finger);
                if !is_known && hold.grips.len() < 2 {
                    let pointer = area.inside(client);
                    let held = viewport.to_canvas(pointer);
                    hold.grips.push(Grip {
                        finger,
                        pointer,
                        held,
                    });
                }
            }
        }
    }

    fn move_canvas(&self, event: &web_sys::Event) {
        if self.canvas_hold.borrow().is_none() {
            return;
        }
        silence(event);
        let Some(renderer) = self.renderer.get() else {
            return;
        };
        let area = Area::of(&renderer);
        let zoom = self.viewport().zoom;
        let mut starts_with_mouse = false;
        let viewport = {
            let mut hold = self.canvas_hold.borrow_mut();
            let Some(hold) = hold.as_mut() else {
                return;
            };
            for (finger, client) in pointers_of(event) {
                let mut grips = hold.grips.iter_mut();
                if let Some(grip) = grips.find(|grip| grip.finger == finger) {
                    grip.pointer = area.inside(client);
                }
            }
            let Some(first) = hold.grips.first() else {
                return;
            };
            if !hold.is_moving {
                let down = pointers_down(event);
                let first_now = down.iter().find(|(finger, _)| *finger == hold.first);
                let is_near = first_now.is_some_and(|(_, client)| {
                    distance(hold.start, *client) <= self.drag_threshold_px
                });
                if is_near && down.len() < 2 {
                    return;
                }
                hold.is_moving = true;
                starts_with_mouse = first.finger.is_none();
            }
            match hold.grips.get(1) {
                None => Viewport::holding(zoom, first.pointer, first.held),
                Some(second) => {
                    let middle = |one: Point, other: Point| Point {
                        x: f64::midpoint(one.x, other.x),
                        y: f64::midpoint(one.y, other.y),
                    };
                    let on_screen = squared_distance(first.pointer, second.pointer);
                    let on_canvas = squared_distance(first.held, second.held);
                    let zoom = (on_screen / on_canvas).sqrt().clamp(MIN_ZOOM, MAX_ZOOM);
                    Viewport::holding(
                        zoom,
                        middle(first.pointer, second.pointer),
                        middle(first.held, second.held),
                    )
                }
            }
        };
        if starts_with_mouse {
            let mut is_panning = self.is_panning;
            is_panning.set(true);
        }
        self.stop_gliding();
        self.draw_at(viewport);
    }

    /// After something else moved the canvas under the pointers, they hold what is under them now.
    pub(super) fn grip_again(&self) {
        let viewport = self.viewport();
        if let Some(hold) = self.canvas_hold.borrow_mut().as_mut() {
            for grip in &mut hold.grips {
                grip.held = viewport.to_canvas(grip.pointer);
            }
        }
    }

    fn release_canvas(&self, event: &web_sys::Event) {
        let viewport = self.viewport();
        let is_mouse = !is_touch(event);
        let ended = {
            let mut hold = self.canvas_hold.borrow_mut();
            let Some(held) = hold.as_mut() else {
                return;
            };
            let gone = pointers_of(event);
            held.grips
                .retain(|grip| !gone.iter().any(|(finger, _)| *finger == grip.finger));
            if let Some(left) = held.grips.first_mut() {
                left.held = viewport.to_canvas(left.pointer);
                None
            } else {
                hold.take()
            }
        };
        if is_mouse {
            silence(event);
        } else {
            event.stop_immediate_propagation();
            self.touches_ended.note(None, page::now());
        }
        if ended.is_some_and(|ended| ended.is_moving && is_mouse) {
            self.swallow_next_click();
            let mut is_panning = self.is_panning;
            is_panning.set(false);
        }
    }

    /// `is_zoom_key_held` is about the key on the keyboard. A pinch on a touchpad says Ctrl as well, with no key.
    pub(super) fn wheel(&self, event: &web_sys::Event, is_zoom_key_held: bool) {
        let (Some(event), Some(renderer)) = (event.dyn_ref::<WheelEvent>(), self.renderer.get())
        else {
            return;
        };
        if target_of(event).is_some_and(|target| is_in(&target, ".nowheel")) {
            if event.ctrl_key() {
                event.prevent_default();
            }
            return;
        }
        silence(event);
        let wheel = Wheel {
            delta_x: event.delta_x(),
            delta_y: event.delta_y(),
            delta_mode: event.delta_mode(),
            ctrl_key: event.ctrl_key(),
            shift_key: event.shift_key(),
        };
        let is_mac = is_mac_by(|navigator| navigator.user_agent().ok());
        let is_command = event.meta_key() && is_mac_by(|navigator| navigator.platform().ok());
        let viewport = self.viewport();
        let next = if event.ctrl_key() || is_command {
            let pointer = Area::of(&renderer).inside(client_point(event));
            let zoom = wheel.zoomed(viewport.zoom, is_mac);
            #[expect(clippy::float_cmp, reason = "the library compares them like this")]
            if is_zoom_key_held && zoom == viewport.zoom {
                // Nothing changes at the end of the zoom, so what moves the canvas goes on.
                return;
            }
            Viewport::holding(zoom, pointer, viewport.to_canvas(pointer))
        } else {
            wheel.panned(viewport, is_mac)
        };
        self.place(next);
    }

    // A card.

    fn with_card<Found>(
        &self,
        key: &str,
        with: impl FnOnce(&mut CardHold) -> Found,
    ) -> Option<Found> {
        let mut holds = self.card_holds.borrow_mut();
        holds.iter_mut().find(|hold| &*hold.key == key).map(with)
    }

    /// A finger that comes to a card that is held already begins the drag anew, as in the original.
    fn hold_card(&self, event: &web_sys::Event, card: &WebElement, key: &str) {
        let (Some(root), Some(node)) = (self.root.get(), self.peek_node(key)) else {
            return;
        };
        let Some(client) = first_pointer(event) else {
            return;
        };
        event.stop_immediate_propagation();
        let area = Area::of(&root);
        let pointer = area.inside(client);
        let (before, mut listeners) = {
            let mut holds = self.card_holds.borrow_mut();
            let place = holds.iter().position(|hold| *hold.key == *key);
            let before = place.map(|place| holds.swap_remove(place));
            before.map_or_else(Default::default, |hold| (hold.by, hold._listeners))
        };
        let is_touch = is_touch(event);
        if !before.iter().any(|by| by.is_some() == is_touch) {
            let (to_move, to_release) = (Rc::clone(&node.id), Rc::clone(&node.id));
            let moved = move |this: &Self, event: &web_sys::Event| this.move_card(&to_move, event);
            let released =
                move |this: &Self, event: &web_sys::Event| this.release_card(&to_release, event);
            listeners.extend(if is_touch {
                self.finger_listeners(card, moved, released)
            } else {
                self.mouse_listeners(moved, released)
            });
        }
        let now = pointers_of(event).into_iter().map(|(finger, _)| finger);
        self.card_holds.borrow_mut().push(CardHold {
            key: node.id,
            element: card.clone(),
            by: before.into_iter().chain(now).collect(),
            area,
            is_moving: false,
            is_aborted: false,
            has_moved: false,
            pointer,
            start: pointer,
            last: self.viewport().to_canvas(pointer),
            grip: Point::default(),
            position: node.position,
            is_auto_panning: false,
            auto_pan: None,
            _listeners: listeners,
        });
    }

    fn move_card(&self, key: &Rc<str>, event: &web_sys::Event) {
        let changed = pointers_of(event);
        let is_held =
            |hold: &mut CardHold| changed.iter().any(|(finger, _)| hold.by.contains(finger));
        if self.with_card(key, is_held) != Some(true) {
            return;
        }
        silence(event);
        let Some(client) = first_pointer(event) else {
            return;
        };
        let viewport = self.viewport();
        let node = self.peek_node(key);
        let mut starts = false;
        let mut starts_auto_pan = false;
        let on_canvas = self.with_card(key, |hold| {
            if fingers_down(event) > 1 || node.is_none() {
                hold.is_aborted = true;
            }
            if hold.is_aborted {
                hold.auto_pan = None;
                return None;
            }
            let pointer = hold.area.inside(client);
            let on_canvas = viewport.to_canvas(pointer);
            if hold.is_moving && !hold.is_auto_panning {
                hold.is_auto_panning = true;
                starts_auto_pan = true;
            }
            if !hold.is_moving && distance(hold.start, pointer) > self.drag_threshold_px {
                // The library looks for what it drags only now, and finds no card that has become fixed.
                if node.as_ref().is_some_and(|node| !node.draggable) {
                    hold.is_aborted = true;
                    return None;
                }
                hold.is_moving = true;
                starts = true;
                // The way to here does not count, so the card does not jump.
                hold.last = on_canvas;
                hold.position = node.map_or(hold.position, |node| node.position);
                hold.grip = Point {
                    x: on_canvas.x - hold.position.x,
                    y: on_canvas.y - hold.position.y,
                };
            }
            Some((pointer, on_canvas))
        });
        let Some((pointer, on_canvas)) = on_canvas.flatten() else {
            return;
        };
        if starts_auto_pan {
            // For the place the pointer had before this move.
            self.auto_pan_card(key);
        }
        if starts && let Some(events) = self.events.get() {
            self.change_node(key, |node| node.dragging = true);
            events.on_drag_start.call(());
        }
        let has_other_place = self.with_card(key, |hold| {
            let is_other = hold.is_moving && hold.last != on_canvas;
            if is_other {
                hold.pointer = pointer;
            }
            is_other
        });
        if has_other_place == Some(true) {
            self.put_card(key, on_canvas);
        }
    }

    /// Puts the held card where the pointer is on the canvas.
    fn put_card(&self, key: &str, pointer: Point) {
        let moved = self.with_card(key, |hold| {
            hold.last = pointer;
            let position = Point {
                x: pointer.x - hold.grip.x,
                y: pointer.y - hold.grip.y,
            };
            if hold.position == position {
                return None;
            }
            hold.position = position;
            hold.has_moved = true;
            Some(position)
        });
        if let Some(position) = moved.flatten() {
            self.change_node(key, |node| node.position = position);
        }
    }

    /// Moves the canvas along while a card is held near its edge.
    fn auto_pan_card(&self, key: &Rc<str>) {
        let step = self.with_card(key, |hold| {
            (auto_pan(hold.pointer, hold.area.size), hold.last)
        });
        let Some((movement, last)) = step else {
            return;
        };
        if movement.x != 0.0 || movement.y != 0.0 {
            let zoom = self.viewport().zoom;
            self.pan_by(movement);
            let pointer = Point {
                x: last.x - movement.x / zoom,
                y: last.y - movement.y / zoom,
            };
            self.put_card(key, pointer);
        }
        let (this, again) = (self.clone(), Rc::clone(key));
        let frame = Frame::new(move || this.auto_pan_card(&again));
        let ran = self.with_card(key, |hold| std::mem::replace(&mut hold.auto_pan, frame));
        drop(ran);
    }

    fn release_card(&self, key: &str, event: &web_sys::Event) {
        let is_mouse = !is_touch(event);
        if !is_mouse {
            self.touches_ended.note(Some(key), page::now());
        }
        let gone = pointers_of(event);
        let released = self.with_card(key, |hold| {
            let before = hold.by.len();
            hold.by
                .retain(|by| !gone.iter().any(|(finger, _)| finger == by));
            if hold.by.len() == before {
                return None;
            }
            // A finger that is still on the card goes on with nothing begun.
            let was_moving = std::mem::take(&mut hold.is_moving);
            hold.is_auto_panning = false;
            let auto_pan = hold.auto_pan.take();
            let swallows_click = hold.has_moved || !page::is_within(event, &hold.element);
            let is_dropped = was_moving && !hold.is_aborted;
            Some((auto_pan, swallows_click, is_dropped, hold.position))
        });
        let Some((auto_pan, swallows_click, is_dropped, position)) = released.flatten() else {
            return;
        };
        let ended = {
            let mut holds = self.card_holds.borrow_mut();
            let place = holds
                .iter()
                .position(|hold| *hold.key == *key && hold.by.is_empty());
            place.map(|place| holds.swap_remove(place))
        };
        if is_mouse {
            silence(event);
        } else {
            event.stop_immediate_propagation();
        }
        if swallows_click {
            self.swallow_next_click();
        }
        // A card that a second finger stopped keeps the look of one that is dragged, until its next drag. Kept.
        if is_dropped && let Some(node) = self.peek_node(key) {
            self.change_node(key, |node| node.dragging = false);
            if let Some(events) = self.events.get() {
                events.on_drag_stop.call((node.id, position));
            }
        }
        drop((auto_pan, ended));
    }

    /// Moves the selected card one step for an arrow key. `false` when it is no such key or no such card.
    pub(super) fn step_card(
        &self,
        id: &str,
        key: &str,
        is_large: bool,
        moved_text: fn(&str, f64, f64) -> String,
    ) -> bool {
        let (name, x, y) = match key {
            "ArrowUp" => ("up", 0.0, -1.0),
            "ArrowDown" => ("down", 0.0, 1.0),
            "ArrowLeft" => ("left", -1.0, 0.0),
            "ArrowRight" => ("right", 1.0, 0.0),
            _ => return false,
        };
        let node = self.peek_node(id);
        let Some(node) = node.filter(|node| node.draggable && node.selected) else {
            return false;
        };
        let step = ARROW_KEY_STEP * if is_large { LARGE_STEP_FACTOR } else { 1.0 };
        let position = Point {
            x: node.position.x + x * step,
            y: node.position.y + y * step,
        };
        self.change_node(id, |node| node.position = position);
        // Without its fraction, and never as minus zero.
        let whole = |value: f64| value.trunc() + 0.0;
        let mut announcement = self.announcement;
        announcement.set(moved_text(name, whole(position.x), whole(position.y)));
        true
    }

    // A link.

    fn hold_link(&self, event: &web_sys::Event, key: &str) {
        let (Some(root), Some(node), Some(document)) =
            (self.root.get(), self.peek_node(key), page::document())
        else {
            return;
        };
        let handle = node.handle(HandleType::Source, None).cloned();
        let (Some(handle), Some(start)) = (handle, first_pointer(event)) else {
            return;
        };
        let area = Area::of(&root);
        let hear = |name: &'static str, does: fn(&Self, &web_sys::Event)| {
            let this = self.clone();
            Listener::bubble(&document, name, move |event| does(&this, &event))
        };
        self.link.replace(Some(LinkHold {
            key: node.id,
            from_point: handle.center(node.position),
            handle,
            area,
            start,
            is_drawn: false,
            pointer: area.inside(start),
            is_auto_panning: false,
            auto_pan: None,
            target: None,
            _listeners: vec![
                hear("mousemove", Self::move_link),
                hear("mouseup", Self::release_link),
                hear("touchmove", Self::move_link),
                hear("touchend", Self::release_link),
            ],
        }));
    }

    fn move_link(&self, event: &web_sys::Event) {
        let Some(client) = first_pointer(event) else {
            return;
        };
        let viewport = self.viewport();
        let (key, handle, from_point, pointer, starts_auto_pan) = {
            let mut hold = self.link.borrow_mut();
            let Some(hold) = hold.as_mut() else {
                return;
            };
            if !hold.is_drawn && distance(hold.start, client) <= LINK_THRESHOLD_PX {
                return;
            }
            hold.is_drawn = true;
            hold.pointer = hold.area.inside(client);
            if let Some(card) = self.position_of(&hold.key) {
                hold.from_point = hold.handle.center(card);
            }
            let starts_auto_pan = !hold.is_auto_panning;
            hold.is_auto_panning = true;
            (
                Rc::clone(&hold.key),
                hold.handle.clone(),
                hold.from_point,
                hold.pointer,
                starts_auto_pan,
            )
        };
        let near = self.with_ports(|cards| {
            let from = (&*key, handle.id.as_deref());
            let found = closest_handle(viewport.to_canvas(pointer), cards, from);
            found.map(|(near, handle)| port_id(near, handle.id.as_deref(), handle.handle_type))
        });
        if starts_auto_pan {
            self.auto_pan_link();
        }
        let is_near = near.is_some();
        let (to, may_link) = self.port_at(client, near.as_deref(), &key);
        let is_valid = match (is_near, may_link) {
            (_, true) => Some(true),
            (true, false) => Some(false),
            (false, false) => None,
        };
        // The port as the card has it, which is none for one that was not there when the card was measured.
        let found = to.as_ref().and_then(|to| {
            let node = self.peek_node(&to.key)?;
            let handle = node.handle(to.handle_type, to.id.as_deref())?;
            let port = PortName {
                key: node.id.clone(),
                id: handle.id.clone(),
                handle_type: handle.handle_type,
            };
            Some((port, handle.center(node.position), handle.position))
        });
        let snapped = found.as_ref().filter(|_| may_link);
        let next = Connection {
            from: PortName {
                key,
                id: handle.id.clone(),
                handle_type: HandleType::Source,
            },
            from_point,
            from_side: handle.position,
            pointer,
            to_point: snapped.map_or(pointer, |(_, center, _)| viewport.to_screen(*center)),
            to_side: snapped.map_or(handle.position.opposite(), |(.., side)| *side),
            to: found.map(|(port, ..)| port),
            is_valid,
        };
        if let Some(hold) = self.link.borrow_mut().as_mut() {
            hold.target = to.filter(|_| may_link).map(|to| to.key);
        }
        let mut connection = self.connection;
        if connection.peek().as_ref() != Some(&next) {
            connection.set(Some(next));
        }
    }

    /// The port under the pointer, or else the one near it, and whether the link may end there.
    fn port_at(&self, client: Point, near: Option<&str>, from: &str) -> (Option<PortName>, bool) {
        let none = (None, false);
        let Some(document) = page::document() else {
            return none;
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a place in the window is a small number"
        )]
        let below = document.element_from_point(client.x as f32, client.y as f32);
        let below = below.filter(|below| below.class_list().contains("react-flow__handle"));
        let port = below.or_else(|| {
            let selector = format!(".react-flow__handle[data-id=\"{}\"]", near?);
            document.query_selector(&selector).ok().flatten()
        });
        let Some(port) = port else {
            return none;
        };
        let classes = port.class_list();
        let handle_type = if classes.contains("target") {
            HandleType::Target
        } else {
            HandleType::Source
        };
        let Some(key) = port.get_attribute("data-nodeid").map(Rc::<str>::from) else {
            return none;
        };
        let takes_links = classes.contains("connectable") && classes.contains("connectableend");
        let may_link = takes_links
            && handle_type == HandleType::Target
            && self.events.get().is_some_and(|events| {
                events
                    .is_valid_connection
                    .call((Rc::from(from), Rc::clone(&key)))
            });
        let port = PortName {
            key,
            id: port.get_attribute("data-handleid"),
            handle_type,
        };
        (Some(port), may_link)
    }

    fn auto_pan_link(&self) {
        let movement = {
            let hold = self.link.borrow();
            let Some(hold) = hold.as_ref() else {
                return;
            };
            auto_pan(hold.pointer, hold.area.size)
        };
        if movement.x != 0.0 || movement.y != 0.0 {
            self.pan_by(movement);
        }
        let this = self.clone();
        let frame = Frame::new(move || this.auto_pan_link());
        if let Some(hold) = self.link.borrow_mut().as_mut() {
            let ran = std::mem::replace(&mut hold.auto_pan, frame);
            drop(ran);
        }
    }

    fn release_link(&self, event: &web_sys::Event) {
        if fingers_down(event) > 0 {
            return;
        }
        let Some(ended) = self.link.take() else {
            return;
        };
        if let (Some(target), Some(events)) = (&ended.target, self.events.get()) {
            events
                .on_connect
                .call((Rc::clone(&ended.key), Rc::clone(target)));
        }
        let mut connection = self.connection;
        if connection.peek().is_some() {
            connection.set(None);
        }
    }
}

/// The library's name of a port in the page.
pub(super) fn port_id(key: &str, id: Option<&str>, handle_type: HandleType) -> String {
    format!("1-{key}-{}-{}", id.unwrap_or("null"), handle_type.as_str())
}

/// Listens to the canvas until what comes back is dropped.
pub(super) fn listen<Data: Clone + PartialEq + 'static>(
    flow: &Flow<Data>,
    renderer: &WebElement,
) -> Vec<Listener> {
    let target: &EventTarget = renderer.as_ref();
    let is_space_held = Rc::new(Cell::new(false));
    let is_zoom_key_held = Rc::new(Cell::new(false));
    let press = |name: &'static str| {
        let (flow, is_space_held) = (flow.clone(), Rc::clone(&is_space_held));
        Listener::bubble(target, name, move |event| {
            flow.press(&event, is_space_held.get())
        })
    };
    let mut listeners = vec![press("mousedown"), press("touchstart"), {
        let (flow, is_zoom_key_held) = (flow.clone(), Rc::clone(&is_zoom_key_held));
        Listener::bubble(target, "wheel", move |event| {
            flow.wheel(&event, is_zoom_key_held.get());
        })
    }];
    if flow.has_touch_screen {
        listeners.extend(flow.finger_listeners(target, Flow::move_canvas, Flow::release_canvas));
    }
    let Some(window) = page::window() else {
        return listeners;
    };
    let hear =
        |name: &'static str, held: &Rc<Cell<bool>>, does: fn(&web_sys::Event) -> Option<bool>| {
            let held = Rc::clone(held);
            Listener::bubble(&window, name, move |event| {
                if let Some(is_held) = does(&event) {
                    held.set(is_held);
                }
            })
        };
    listeners.extend([
        hear("keydown", &is_space_held, hold_space),
        hear("keyup", &is_space_held, |event| {
            is_space(event).then_some(false)
        }),
        hear("blur", &is_space_held, |_| Some(false)),
        hear("contextmenu", &is_space_held, |_| Some(false)),
        hear("keydown", &is_zoom_key_held, |event| {
            is_zoom_key(event).then_some(true)
        }),
        hear("keyup", &is_zoom_key_held, |event| {
            is_zoom_key(event).then_some(false)
        }),
        hear("blur", &is_zoom_key_held, |_| Some(false)),
        hear("contextmenu", &is_zoom_key_held, |_| Some(false)),
        {
            let flow = flow.clone();
            Listener::bubble(&window, "resize", move |_| flow.take_size())
        },
    ]);
    listeners
}

fn is_space(event: &web_sys::Event) -> bool {
    let event = event.dyn_ref::<web_sys::KeyboardEvent>();
    event.is_some_and(|event| event.code() == "Space")
}

/// Cmd on a Mac, and Ctrl elsewhere.
fn is_zoom_key(event: &web_sys::Event) -> bool {
    let is_mac = is_mac_by(|navigator| navigator.platform().ok());
    let name = if is_mac { "Meta" } else { "Control" };
    let event = event.dyn_ref::<web_sys::KeyboardEvent>();
    event.is_some_and(|event| event.key() == name)
}

/// Space is the canvas's own key, so it does not scroll the page. A button and a field keep it.
fn hold_space(event: &web_sys::Event) -> Option<bool> {
    let key = event
        .dyn_ref::<web_sys::KeyboardEvent>()
        .filter(|_| is_space(event))?;
    if key.ctrl_key() || key.meta_key() || key.shift_key() || key.alt_key() {
        return None;
    }
    let target = target_of(event);
    if target.as_ref().is_some_and(is_field) {
        return None;
    }
    let is_control =
        target.is_some_and(|target| matches!(target.node_name().as_str(), "BUTTON" | "A"));
    if !is_control {
        event.prevent_default();
    }
    Some(true)
}

/// Whether the keys belong to this element: something to type in, or what asks for them with `nokey`.
pub(super) fn is_field(element: &WebElement) -> bool {
    matches!(
        element.node_name().as_str(),
        "INPUT" | "SELECT" | "TEXTAREA"
    ) || element.has_attribute("contenteditable")
        || is_in(element, ".nokey")
}

/// The port a link that starts at a card comes from, for a port that asks how it stands to it.
pub(super) fn is_port(
    port: &PortName,
    key: &str,
    id: Option<&str>,
    handle_type: HandleType,
) -> bool {
    &*port.key == key && port.id.as_deref() == id && port.handle_type == handle_type
}

impl Side {
    /// The class of a port at this side.
    pub(super) const fn handle_class(self) -> &'static str {
        match self {
            Self::Left => "react-flow__handle-left",
            Self::Right => "react-flow__handle-right",
        }
    }
}
