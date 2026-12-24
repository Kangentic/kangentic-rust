//! What a press, a finger, the wheel and the arrow keys do to the canvas.
//!
//! A press on a card moves the card, one on the canvas moves the canvas, and one on a port draws a link. While a
//! card or the canvas is held, nothing else in the window hears the pointer, as in the original.

use std::rc::Rc;

use dioxus::prelude::{ReadableExt, WritableExt};
use kangentic_ui_common::page::{self, Frame, Listener, Timeout};
use kangentic_ui_windows::bridge::use_click_outside_to_close::CLICK_DRAG_THRESHOLD_PX;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, EventTarget, MouseEvent, TouchEvent, TouchList, WheelEvent};

use super::geometry::{
    HandleBounds, HandleType, MAX_ZOOM, MIN_ZOOM, Side, Size, Viewport, Wheel, auto_pan, closest_handle,
};
use super::state::{Connection, Flow, PortName};
use crate::workflow_aria_labels::moved_text;
use crate::workflow_layout::Point;

/// How far a pointer goes before a link is drawn.
const LINK_THRESHOLD_PX: f64 = 1.0;
const ARROW_KEY_STEP: f64 = 5.0;
/// With Shift.
const LARGE_STEP_FACTOR: f64 = 4.0;

/// What a press holds.
pub(super) enum Hold {
    Canvas(CanvasHold),
    Card(CardHold),
}

/// The mouse or a finger on the canvas, and what of the canvas is under it.
struct Grip {
    /// `None` is the mouse.
    finger: Option<i32>,
    pointer: Point,
    held: Point,
}

pub(super) struct CanvasHold {
    /// One, or two fingers.
    grips: Vec<Grip>,
    start: Point,
    /// Whether the canvas moves. It does not before the pointer has gone some way.
    is_moving: bool,
    _listeners: Vec<Listener>,
}

pub(super) struct CardHold {
    key: Rc<str>,
    element: WebElement,
    finger: Option<i32>,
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

fn touches(list: &TouchList) -> impl Iterator<Item = (i32, Point)> {
    let touches = (0..list.length()).filter_map(|index| list.get(index));
    let place = |touch: web_sys::Touch| {
        let client = Point {
            x: f64::from(touch.client_x()),
            y: f64::from(touch.client_y()),
        };
        (touch.identifier(), client)
    };
    touches.map(place).collect::<Vec<_>>().into_iter()
}

/// The pointers that changed, by their finger. The mouse is `None`.
fn pointers_of(event: &web_sys::Event) -> Vec<(Option<i32>, Point)> {
    if let Some(event) = event.dyn_ref::<TouchEvent>() {
        let changed = event.changed_touches();
        return touches(&changed)
            .map(|(finger, client)| (Some(finger), client))
            .collect();
    }
    let mouse = event.dyn_ref::<MouseEvent>().map(|event| {
        let client = Point {
            x: f64::from(event.client_x()),
            y: f64::from(event.client_y()),
        };
        (None, client)
    });
    mouse.into_iter().collect()
}

fn fingers_down(event: &web_sys::Event) -> u32 {
    event
        .dyn_ref::<TouchEvent>()
        .map_or(0, |event| event.touches().length())
}

fn is_mac_by(read: impl Fn(&web_sys::Navigator) -> Option<String>) -> bool {
    let navigator = page::window().map(|window| window.navigator());
    let text = navigator.as_ref().and_then(read).unwrap_or_default();
    text.to_ascii_lowercase().contains("mac")
}

impl Flow {
    /// The ends of a press that began with the mouse or with a finger.
    fn hold_listeners(
        &self,
        finger: Option<i32>,
        moved: fn(&Self, &web_sys::Event),
        released: fn(&Self, &web_sys::Event),
    ) -> Vec<Listener> {
        let Some(window) = page::window() else {
            return Vec::new();
        };
        let hear = |name: &'static str, does: fn(&Self, &web_sys::Event)| {
            let this = self.clone();
            Listener::capture(&window, name, move |event| does(&this, &event))
        };
        if finger.is_some() {
            return vec![
                hear("touchmove", moved),
                hear("touchend", released),
                hear("touchcancel", released),
            ];
        }
        let quiet = |name| Listener::capture(&window, name, |event| silence(&event));
        vec![
            hear("mousemove", moved),
            hear("mouseup", released),
            quiet("dragstart"),
            quiet("selectstart"),
        ]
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
            || event.dyn_ref::<TouchEvent>().is_some_and(TouchEvent::ctrl_key),
            MouseEvent::ctrl_key,
        );
        let card = closest(&target, ".react-flow__node");
        let is_free = self.hold.borrow().is_none();

        if button == 0
            && is_free
            && let Some(card) = card.as_ref().filter(|_| !is_in(&target, ".nodrag"))
            && let Some(key) = card.get_attribute("data-id")
            && self.peek_node(&key).is_some_and(|node| node.draggable)
        {
            self.hold_card(event, card, &key);
            return;
        }

        let is_middle_on_card = button == 1 && (card.is_some() || is_in(&target, ".react-flow__edge"));
        let moves_canvas = is_middle_on_card
            || (self.connection.peek().is_none()
                && !is_in(&target, ".nopan")
                && (!is_ctrl || is_space_held)
                && button <= 1);
        if moves_canvas {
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
        self.stop_gliding();
        let (area, viewport) = (Area::of(renderer), self.viewport());
        let grips = pointers_of(event).into_iter().map(|(finger, client)| {
            let pointer = area.inside(client);
            Grip {
                finger,
                pointer,
                held: viewport.to_canvas(pointer),
            }
        });
        let grips: Vec<Grip> = grips.collect();
        let mut hold = self.hold.borrow_mut();
        match &mut *hold {
            // A second finger. A third does nothing.
            Some(Hold::Canvas(held)) => {
                let free = 2_usize.saturating_sub(held.grips.len());
                let more = grips.into_iter().filter(|grip| grip.finger.is_some());
                held.grips.extend(more.take(free));
            }
            Some(Hold::Card(_)) => {}
            None => {
                let Some(first) = grips.first() else {
                    return;
                };
                let (finger, start) = (first.finger, first.pointer);
                *hold = Some(Hold::Canvas(CanvasHold {
                    grips: grips.into_iter().take(2).collect(),
                    start,
                    is_moving: false,
                    _listeners: self.hold_listeners(finger, Self::move_canvas, Self::release_canvas),
                }));
            }
        }
    }

    fn move_canvas(&self, event: &web_sys::Event) {
        silence(event);
        let Some(renderer) = self.renderer.get() else {
            return;
        };
        let area = Area::of(&renderer);
        let zoom = self.viewport().zoom;
        let mut starts_with_mouse = false;
        let viewport = {
            let mut hold = self.hold.borrow_mut();
            let Some(Hold::Canvas(hold)) = &mut *hold else {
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
                let is_far = distance(hold.start, first.pointer) > CLICK_DRAG_THRESHOLD_PX;
                if !is_far && fingers_down(event) < 2 {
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
                    let on_screen = distance(first.pointer, second.pointer);
                    let on_canvas = distance(first.held, second.held);
                    let zoom = (on_screen / on_canvas).clamp(MIN_ZOOM, MAX_ZOOM);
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
        self.place(viewport);
    }

    fn release_canvas(&self, event: &web_sys::Event) {
        let viewport = self.viewport();
        let is_mouse = event.dyn_ref::<TouchEvent>().is_none();
        let ended = {
            let mut hold = self.hold.borrow_mut();
            let Some(Hold::Canvas(held)) = &mut *hold else {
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
        }
        let Some(Hold::Canvas(ended)) = ended else {
            return;
        };
        if ended.is_moving && is_mouse {
            self.swallow_next_click();
            let mut is_panning = self.is_panning;
            is_panning.set(false);
        }
    }

    pub(super) fn wheel(&self, event: &web_sys::Event) {
        let (Some(event), Some(renderer)) = (event.dyn_ref::<WheelEvent>(), self.renderer.get()) else {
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
            let pointer = Area::of(&renderer).inside(Point {
                x: f64::from(event.client_x()),
                y: f64::from(event.client_y()),
            });
            let zoom = wheel.zoomed(viewport.zoom, is_mac);
            Viewport::holding(zoom, pointer, viewport.to_canvas(pointer))
        } else {
            wheel.panned(viewport, is_mac)
        };
        self.place(next);
    }

    // A card.

    fn hold_card(&self, event: &web_sys::Event, card: &WebElement, key: &str) {
        let (Some(root), Some(node)) = (self.root.get(), self.peek_node(key)) else {
            return;
        };
        let Some((finger, client)) = pointers_of(event).first().copied() else {
            return;
        };
        event.stop_immediate_propagation();
        let area = Area::of(&root);
        let pointer = area.inside(client);
        self.hold.replace(Some(Hold::Card(CardHold {
            key: node.id,
            element: card.clone(),
            finger,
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
            _listeners: self.hold_listeners(finger, Self::move_card, Self::release_card),
        })));
    }

    fn move_card(&self, event: &web_sys::Event) {
        silence(event);
        let viewport = self.viewport();
        let mut starts = false;
        let mut starts_auto_pan = false;
        let (pointer, on_canvas) = {
            let mut hold = self.hold.borrow_mut();
            let Some(Hold::Card(hold)) = &mut *hold else {
                return;
            };
            let mut pointers = pointers_of(event).into_iter();
            let Some((_, client)) = pointers.find(|(finger, _)| *finger == hold.finger) else {
                return;
            };
            let node = self.peek_node(&hold.key);
            if fingers_down(event) > 1 || node.is_none() {
                hold.is_aborted = true;
            }
            if hold.is_aborted {
                hold.auto_pan = None;
                return;
            }
            let pointer = hold.area.inside(client);
            let on_canvas = viewport.to_canvas(pointer);
            if hold.is_moving && !hold.is_auto_panning {
                hold.is_auto_panning = true;
                starts_auto_pan = true;
            }
            if !hold.is_moving && distance(hold.start, pointer) > CLICK_DRAG_THRESHOLD_PX {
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
            (pointer, on_canvas)
        };
        if starts_auto_pan {
            // For the place the pointer had before this move.
            self.auto_pan_card();
        }
        if starts {
            let key = self.held_card();
            if let (Some(key), Some(events)) = (key, self.events.get()) {
                self.change_node(&key, |node| node.dragging = true);
                events.on_drag_start.call(());
            }
        }
        let has_other_place = match &mut *self.hold.borrow_mut() {
            Some(Hold::Card(hold)) if hold.is_moving && hold.last != on_canvas => {
                hold.pointer = pointer;
                true
            }
            _ => false,
        };
        if has_other_place {
            self.put_card(on_canvas);
        }
    }

    fn held_card(&self) -> Option<Rc<str>> {
        match &*self.hold.borrow() {
            Some(Hold::Card(hold)) => Some(Rc::clone(&hold.key)),
            _ => None,
        }
    }

    /// Puts the held card where the pointer is on the canvas.
    fn put_card(&self, pointer: Point) {
        let moved = {
            let mut hold = self.hold.borrow_mut();
            let Some(Hold::Card(hold)) = &mut *hold else {
                return;
            };
            hold.last = pointer;
            let position = Point {
                x: pointer.x - hold.grip.x,
                y: pointer.y - hold.grip.y,
            };
            if hold.position == position {
                return;
            }
            hold.position = position;
            hold.has_moved = true;
            (Rc::clone(&hold.key), position)
        };
        let (key, position) = moved;
        self.change_node(&key, |node| node.position = position);
    }

    /// Moves the canvas along while a card is held near its edge.
    fn auto_pan_card(&self) {
        let step = {
            let hold = self.hold.borrow();
            let Some(Hold::Card(hold)) = &*hold else {
                return;
            };
            (auto_pan(hold.pointer, hold.area.size), hold.last)
        };
        let (movement, last) = step;
        if movement.x != 0.0 || movement.y != 0.0 {
            let zoom = self.viewport().zoom;
            self.pan_by(movement);
            self.put_card(Point {
                x: last.x - movement.x / zoom,
                y: last.y - movement.y / zoom,
            });
        }
        let this = self.clone();
        let frame = Frame::new(move || this.auto_pan_card());
        if let Some(Hold::Card(hold)) = &mut *self.hold.borrow_mut() {
            let ran = std::mem::replace(&mut hold.auto_pan, frame);
            drop(ran);
        }
    }

    fn release_card(&self, event: &web_sys::Event) {
        let ended = {
            let mut hold = self.hold.borrow_mut();
            let is_over = match &*hold {
                Some(Hold::Card(hold)) => {
                    let mut gone = pointers_of(event).into_iter();
                    gone.any(|(finger, _)| finger == hold.finger)
                }
                _ => false,
            };
            if is_over { hold.take() } else { None }
        };
        if event.dyn_ref::<TouchEvent>().is_none() {
            silence(event);
        } else {
            event.stop_immediate_propagation();
        }
        let Some(Hold::Card(ended)) = ended else {
            return;
        };
        if ended.has_moved || !page::is_within(event, &ended.element) {
            self.swallow_next_click();
        }
        let is_there = self.peek_node(&ended.key).is_some();
        if !ended.is_moving {
            return;
        }
        self.change_node(&ended.key, |node| node.dragging = false);
        if let Some(events) = self.events.get().filter(|_| is_there && !ended.is_aborted) {
            events.on_drag_stop.call((Rc::clone(&ended.key), ended.position));
        }
    }

    /// Moves the selected card one step for an arrow key. `false` when it is no such key or no such card.
    pub(super) fn step_card(&self, id: &str, key: &str, is_large: bool) -> bool {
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
        let pointer = pointers_of(event).first().copied();
        let (Some(handle), Some((_, start))) = (handle, pointer) else {
            return;
        };
        let area = Area::of(&root);
        let hear = |name: &'static str, does: fn(&Self, &web_sys::Event)| {
            let this = self.clone();
            Listener::bubble(&document, name, move |event| does(&this, &event))
        };
        self.link.replace(Some(LinkHold {
            key: node.id,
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
        let Some((_, client)) = pointers_of(event).first().copied() else {
            return;
        };
        let viewport = self.viewport();
        let (key, handle, pointer, starts_auto_pan) = {
            let mut hold = self.link.borrow_mut();
            let Some(hold) = hold.as_mut() else {
                return;
            };
            if !hold.is_drawn && distance(hold.start, client) <= LINK_THRESHOLD_PX {
                return;
            }
            hold.is_drawn = true;
            hold.pointer = hold.area.inside(client);
            let starts_auto_pan = !hold.is_auto_panning;
            hold.is_auto_panning = true;
            (
                Rc::clone(&hold.key),
                hold.handle.clone(),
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
        let from_card = self.position_of(&key).unwrap_or_default();
        let next = Connection {
            from: PortName {
                key,
                id: handle.id.clone(),
                handle_type: HandleType::Source,
            },
            from_point: handle.center(from_card),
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
            && self
                .events
                .get()
                .is_some_and(|events| events.is_valid_connection.call((Rc::from(from), Rc::clone(&key))));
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
            events.on_connect.call((Rc::clone(&ended.key), Rc::clone(target)));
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
pub(super) fn listen(flow: &Flow, renderer: &WebElement) -> Vec<Listener> {
    let target: &EventTarget = renderer.as_ref();
    let is_space_held = Rc::new(std::cell::Cell::new(false));
    let press = |name: &'static str| {
        let (flow, is_space_held) = (flow.clone(), Rc::clone(&is_space_held));
        Listener::bubble(target, name, move |event| flow.press(&event, is_space_held.get()))
    };
    let mut listeners = vec![press("mousedown"), press("touchstart"), {
        let flow = flow.clone();
        Listener::bubble(target, "wheel", move |event| flow.wheel(&event))
    }];
    let Some(window) = page::window() else {
        return listeners;
    };
    let hear = |name: &'static str, does: fn(&web_sys::Event) -> Option<bool>| {
        let is_space_held = Rc::clone(&is_space_held);
        Listener::bubble(&window, name, move |event| {
            if let Some(is_held) = does(&event) {
                is_space_held.set(is_held);
            }
        })
    };
    listeners.extend([
        hear("keydown", hold_space),
        hear("keyup", |event| is_space(event).then_some(false)),
        hear("blur", |_| Some(false)),
        hear("contextmenu", |_| Some(false)),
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
    let is_control = target.is_some_and(|target| matches!(target.node_name().as_str(), "BUTTON" | "A"));
    if !is_control {
        event.prevent_default();
    }
    Some(true)
}

/// Whether the keys belong to this element: something to type in, or what asks for them with `nokey`.
pub(super) fn is_field(element: &WebElement) -> bool {
    matches!(element.node_name().as_str(), "INPUT" | "SELECT" | "TEXTAREA")
        || element.has_attribute("contenteditable")
        || is_in(element, ".nokey")
}

/// The port a link that starts at a card comes from, for a port that asks how it stands to it.
pub(super) fn is_port(port: &PortName, key: &str, id: Option<&str>, handle_type: HandleType) -> bool {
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
