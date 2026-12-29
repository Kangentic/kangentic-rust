//! What a press, a finger, the wheel and the arrow keys do to the canvas.
//!
//! A press on a card moves the card, one on the canvas moves the canvas, and one on a port draws a link. While a
//! card or the canvas is held, nothing else in the window hears the pointer, as in the original.
//!
//! This is what talks to the page. What a pointer does to the canvas, a card or a link is worked out in `panning`,
//! `dragging` and `linking`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::{ReadableExt, WritableExt};
use kangentic_page::page::{self, Frame, Listener, Timeout};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Element as WebElement, EventTarget, KeyboardEvent, MouseEvent, TouchEvent, TouchList,
    WheelEvent,
};

use super::dragging::{Dragging, HeldCard};
use super::geometry::{HandleType, Point, Side, Size, Wheel, closest_handle};
use super::keys::{HeldKey, KeyStroke, KeyTarget, Modifiers};
use super::linking::{FoundPort, LinkEnd, Linking, SeenPort};
use super::pointers::{Area, Pointer, Press};
use super::state::{Flow, PortName};

const ARROW_KEY_STEP: f64 = 5.0;
/// With Shift.
const LARGE_STEP_FACTOR: f64 = 4.0;

/// A card under the mouse or under fingers.
pub(super) struct CardHold {
    key: Rc<str>,
    element: WebElement,
    drag: Dragging,
    auto_pan: Option<Frame>,
    listeners: Vec<Listener>,
}

pub(super) struct LinkHold {
    linking: Linking,
    auto_pan: Option<Frame>,
    _listeners: Vec<Listener>,
}

/// Takes the click that follows a drag away from everybody.
pub(super) struct SwallowedClick {
    _listener: Option<Listener>,
    _end: Option<Timeout>,
}

fn area_of(element: &WebElement) -> Area {
    let rect = element.get_bounding_client_rect();
    Area {
        left: rect.left(),
        top: rect.top(),
        size: Size {
            width: rect.width(),
            height: rect.height(),
        },
    }
}

/// Nobody else hears it, and the browser does nothing with it.
fn silence(event: &web_sys::Event) {
    event.prevent_default();
    event.stop_immediate_propagation();
}

/// Nobody else hears it. A finger keeps what the browser does with it, such as the click of a tap.
fn keep(event: &web_sys::Event) {
    if !is_touch(event) {
        event.prevent_default();
    }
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

fn pointers(event: &web_sys::Event, fingers: fn(&TouchEvent) -> TouchList) -> Vec<Pointer> {
    let Some(event) = event.dyn_ref::<TouchEvent>() else {
        return vec![Pointer {
            finger: None,
            client: client_point(event),
        }];
    };
    let fingers = fingers(event);
    let fingers = (0..fingers.length()).filter_map(|index| fingers.get(index));
    fingers
        .map(|finger| Pointer {
            finger: Some(finger.identifier()),
            client: client_point(&finger),
        })
        .collect()
}

/// The mouse, or the fingers that changed.
fn changed_by(event: &web_sys::Event) -> Vec<Pointer> {
    pointers(event, TouchEvent::changed_touches)
}

/// The mouse, or every finger on the screen, on the canvas or not.
fn down_in(event: &web_sys::Event) -> Vec<Pointer> {
    pointers(event, TouchEvent::touches)
}

/// Where the library takes the pointer to be: the mouse, or the first finger on the screen, whichever moved.
fn first_pointer(event: &web_sys::Event) -> Option<Point> {
    down_in(event).first().map(|pointer| pointer.client)
}

fn is_touch(event: &web_sys::Event) -> bool {
    event.has_type::<TouchEvent>()
}

/// Whether this computer has a touch screen. Without one the library does not listen to fingers.
pub(super) fn has_touch_screen() -> bool {
    let root = page::document().and_then(|document| document.document_element());
    let hears_touches = root.is_some_and(|root| {
        js_sys::Reflect::has(&root, &JsValue::from("ontouchstart")) == Ok(true)
    });
    let fingers = page::window().map(|window| window.navigator().max_touch_points());
    hears_touches || fingers.is_some_and(|fingers| fingers > 0)
}

fn is_mac_by(read: fn(&web_sys::Navigator) -> Result<String, JsValue>) -> bool {
    let text = page::window().and_then(|window| read(&window.navigator()).ok());
    text.is_some_and(|text| text.to_ascii_lowercase().contains("mac"))
}

impl<Data: Clone + PartialEq + 'static> Flow<Data> {
    /// Hears the mouse until it is let go, before anybody else in the window does.
    fn mouse_listeners(
        &self,
        moved: impl Fn(&Self, &web_sys::Event) + 'static,
        released: impl Fn(&Self, &web_sys::Event) + 'static,
    ) -> Vec<Listener> {
        let (to_move, to_release) = (self.clone(), self.clone());
        let hear = |window: web_sys::Window| {
            let quiet = |name| Listener::capture(&window, name, |event| silence(&event));
            vec![
                Listener::capture(&window, "mousemove", move |event| moved(&to_move, &event)),
                Listener::capture(&window, "mouseup", move |event| {
                    released(&to_release, &event);
                }),
                quiet("dragstart"),
                quiet("selectstart"),
            ]
        };
        page::window().map(hear).unwrap_or_default()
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
        let this = self.clone();
        let click = page::window().map(|window| SwallowedClick {
            _listener: Some(Listener::capture(&window, "click", |event| silence(&event))),
            _end: Timeout::new(0, move || drop(this.swallowed_click.take())),
        });
        self.swallowed_click.replace(click);
    }

    /// A press on the canvas or on something in it. `None` when nothing here takes it.
    fn press(
        &self,
        event: &web_sys::Event,
        renderer: &WebElement,
        is_space_held: bool,
    ) -> Option<()> {
        let target = target_of(event)?;
        let modifiers = modifiers_of(event);
        let card = closest(&target, ".react-flow__node");
        let button = event.dyn_ref().map_or(0, MouseEvent::button);

        if button == 0
            && let Some(card) = card.as_ref().filter(|_| !is_in(&target, ".nodrag"))
            && let Some(key) = card.get_attribute("data-id")
            && self.with_node(&key, |node| node.draggable) == Some(true)
            && !self.is_after_touch(event, Some(&key))
        {
            return self.hold_card(event, card, &key);
        }

        let press = Press {
            button,
            is_ctrl: modifiers.ctrl,
            is_space_held,
            is_linking: self.connection.peek().is_some(),
            is_on_card: card.is_some(),
            is_on_line: is_in(&target, ".react-flow__edge"),
            is_in_nopan: is_in(&target, ".nopan"),
        };
        if press.moves_canvas() && !self.is_after_touch(event, None) {
            self.hold_canvas(event, renderer);
            return Some(());
        }

        let port = closest(&target, ".react-flow__handle.connectablestart");
        let port = port.filter(|_| button == 0)?;
        self.hold_link(event, &port.get_attribute("data-nodeid")?)
    }

    // The canvas.

    fn hold_canvas(&self, event: &web_sys::Event, renderer: &WebElement) {
        event.stop_immediate_propagation();
        let (changed, down) = (changed_by(event).len(), down_in(event));
        let (area, viewport) = (area_of(renderer), self.viewport());
        let begins = self
            .panning
            .borrow_mut()
            .press(changed, &down, area, viewport);
        if begins {
            self.stop_gliding();
            // The canvas always hears the fingers on it.
            let listeners = if is_touch(event) {
                Vec::new()
            } else {
                self.mouse_listeners(Self::move_canvas, Self::release_canvas)
            };
            self.mouse_on_canvas.replace(listeners);
        }
    }

    fn move_canvas(&self, event: &web_sys::Event) {
        let is_held = self.panning.borrow().is_held();
        if let Some(renderer) = self.renderer.get().filter(|_| is_held) {
            silence(event);
            let (changed, down) = (changed_by(event), down_in(event));
            let (area, zoom) = (area_of(&renderer), self.viewport().zoom);
            let threshold = self.drag_threshold_px;
            let mut panning = self.panning.borrow_mut();
            let moved = panning.go(&changed, &down, area, zoom, threshold);
            drop(panning);
            if let Some(moved) = moved {
                if moved.starts_with_mouse {
                    let mut is_panning = self.is_panning;
                    is_panning.set(true);
                }
                self.stop_gliding();
                self.draw_at(moved.viewport);
            }
        }
    }

    fn release_canvas(&self, event: &web_sys::Event) {
        let is_held = self.panning.borrow().is_held();
        if !is_held {
            return;
        }
        let gone = changed_by(event);
        let ended = self.panning.borrow_mut().lift(&gone, self.viewport());
        keep(event);
        if is_touch(event) {
            self.touches_ended.note(None, page::now());
        } else {
            let heard = self.mouse_on_canvas.take();
            if ended == Some(true) {
                self.swallow_next_click();
                let mut is_panning = self.is_panning;
                is_panning.set(false);
            }
            drop(heard);
        }
    }

    /// `is_zoom_key_held` is about the key on the keyboard. A pinch on a touchpad says Ctrl as well, with no key.
    fn wheel(&self, event: &WheelEvent, renderer: &WebElement, is_zoom_key_held: bool) {
        if target_of(event).is_some_and(|target| is_in(&target, ".nowheel")) {
            if event.ctrl_key() {
                event.prevent_default();
            }
            return;
        }
        let wheel = Wheel {
            delta_x: event.delta_x(),
            delta_y: event.delta_y(),
            delta_mode: event.delta_mode(),
            ctrl_key: event.ctrl_key(),
            shift_key: event.shift_key(),
        };
        let pointer = area_of(renderer).inside(client_point(event));
        let is_mac = is_mac_by(web_sys::Navigator::user_agent);
        let next = wheel.turned(self.viewport(), pointer, is_zoom_key_held, is_mac);
        event.prevent_default();
        // Nothing changes at the end of the zoom, so what moves the canvas goes on.
        if let Some(next) = next {
            event.stop_immediate_propagation();
            self.place(next);
        }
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

    fn take_card(&self, key: &str) -> Option<CardHold> {
        let mut holds = self.card_holds.borrow_mut();
        let place = holds.iter().position(|hold| &*hold.key == key)?;
        Some(holds.swap_remove(place))
    }

    /// A card that was fixed, hidden or taken away is let go by the fingers on it.
    pub(super) fn loosen_cards(&self) {
        let nodes = self.nodes.peek();
        let is_free = |key: &str| {
            let node = nodes.iter().find(|node| &*node.id == key);
            node.is_some_and(|node| node.draggable && !node.hidden)
        };
        let mut holds = self.card_holds.borrow_mut();
        holds.retain_mut(|hold| is_free(&hold.key) || hold.drag.loosen());
        self.last_places.borrow_mut().retain(|key, _| is_free(key));
    }

    /// A finger that comes to a card that is held already begins the drag anew, as in the original.
    fn hold_card(&self, event: &web_sys::Event, card: &WebElement, key: &str) -> Option<()> {
        let (root, node, client) = (
            self.root.get()?,
            self.peek_node(key)?,
            first_pointer(event)?,
        );
        event.stop_immediate_propagation();
        let (mut by, mut listeners) = (Vec::new(), Vec::new());
        let mut place = self.last_places.borrow().get(key).copied();
        if let Some(hold) = self.take_card(key) {
            (by, place) = hold.drag.into_parts();
            listeners = hold.listeners;
        }
        let is_touch = is_touch(event);
        if !by.iter().any(|by| by.is_some() == is_touch) {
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
        by.extend(changed_by(event).iter().map(|pointer| pointer.finger));
        let (area, viewport) = (area_of(&root), self.viewport());
        self.card_holds.borrow_mut().push(CardHold {
            key: node.id,
            element: card.clone(),
            drag: Dragging::new(by, area, client, viewport, place),
            auto_pan: None,
            listeners,
        });
        Some(())
    }

    fn move_card(&self, key: &Rc<str>, event: &web_sys::Event) {
        let changed = changed_by(event);
        let is_held = self.with_card(key, |hold| hold.drag.is_held_by(&changed));
        let Some(client) = first_pointer(event).filter(|_| is_held == Some(true)) else {
            return;
        };
        silence(event);
        let (viewport, fingers) = (self.viewport(), down_in(event).len());
        let card = self.with_node(key, |node| HeldCard {
            position: node.position,
            draggable: node.draggable,
        });
        let went = self.with_card(key, |hold| {
            let threshold = self.drag_threshold_px;
            hold.drag.go(client, fingers, card, viewport, threshold)
        });
        if let Some(went) = went.flatten() {
            if let Some(movement) = went.along {
                self.pan_by(movement);
                self.auto_pan_card_next(key);
            }
            if went.starts {
                self.change_node(key, |node| node.dragging = true);
                self.tell(|events| events.on_drag_start.call(()));
            }
            let position = self.with_card(key, |hold| hold.drag.follow(went));
            self.put_card(key, position.flatten());
        }
    }

    fn put_card(&self, key: &str, position: Option<Point>) {
        if let Some(position) = position {
            self.change_node(key, |node| node.position = position);
        }
    }

    /// Moves the canvas along while a card is held near its edge.
    fn auto_pan_card(&self, key: &Rc<str>) {
        let (zoom, is_there) = (self.viewport().zoom, self.position_of(key).is_some());
        let along = self.with_card(key, |hold| hold.drag.auto_pan(zoom, is_there));
        if let Some(along) = along.flatten() {
            self.pan_by(along.movement);
            self.put_card(key, along.position);
            self.auto_pan_card_next(key);
        }
    }

    fn auto_pan_card_next(&self, key: &Rc<str>) {
        let (this, again) = (self.clone(), Rc::clone(key));
        let frame = Frame::new(move || this.auto_pan_card(&again));
        let ran = self.with_card(key, |hold| std::mem::replace(&mut hold.auto_pan, frame));
        drop(ran);
    }

    fn pan_by(&self, movement: Point) {
        if movement != Point::default() {
            self.place(self.viewport().moved_by(movement));
        }
    }

    fn release_card(&self, key: &str, event: &web_sys::Event) {
        if is_touch(event) {
            self.touches_ended.note(Some(key), page::now());
        }
        let gone = changed_by(event);
        let lifted = self.with_card(key, |hold| {
            let lifted = hold.drag.lift(&gone)?;
            let is_outside = !page::is_within(event, &hold.element);
            Some((lifted, is_outside))
        });
        if let Some((lifted, is_outside)) = lifted.flatten() {
            let ended = lifted.is_over.then(|| self.take_card(key));
            keep(event);
            // The library takes a card that was fixed meanwhile for one the pointer is not on.
            if lifted.has_moved || lifted.is_loose || is_outside {
                self.swallow_next_click();
            }
            self.put_card(key, lifted.place);
            // A card that a second finger stopped keeps the look of one that is dragged, until its next drag. Kept.
            if let Some((node, place)) = self.peek_node(key).zip(lifted.dropped_at) {
                self.change_node(key, |node| node.dragging = false);
                self.tell(|events| events.on_drag_stop.call((node.id, place)));
            }
            let ended = ended.flatten().filter(|_| !lifted.is_loose);
            if let Some((_, Some(place))) = ended.map(|hold| hold.drag.into_parts()) {
                self.last_places.borrow_mut().insert(key.into(), place);
            }
        }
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

    fn hold_link(&self, event: &web_sys::Event, key: &str) -> Option<()> {
        let (root, node, document) = (self.root.get()?, self.peek_node(key)?, page::document()?);
        let handle = node.handle(HandleType::Source, None)?.clone();
        let client = first_pointer(event)?;
        let hear = |name: &'static str, does: fn(&Self, &web_sys::Event)| {
            let this = self.clone();
            Listener::bubble(&document, name, move |event| does(&this, &event))
        };
        self.link.replace(Some(LinkHold {
            linking: Linking::new(node.id, handle, node.position, area_of(&root), client),
            auto_pan: None,
            _listeners: vec![
                hear("mousemove", Self::move_link),
                hear("mouseup", Self::release_link),
                hear("touchmove", Self::move_link),
                hear("touchend", Self::release_link),
            ],
        }));
        Some(())
    }

    fn with_link<Found>(&self, with: impl FnOnce(&mut LinkHold) -> Found) -> Option<Found> {
        self.link.borrow_mut().as_mut().map(with)
    }

    fn move_link(&self, event: &web_sys::Event) {
        if let Some(client) = first_pointer(event) {
            self.draw_link(client);
        }
    }

    /// Draws the link to where the pointer is now. `None` before the pointer has gone some way.
    fn draw_link(&self, client: Point) -> Option<()> {
        // The card may move meanwhile. One that is gone leaves the line where it was.
        let key = self.with_link(|link| Rc::clone(link.linking.key()))?;
        let card = self.position_of(&key);
        let is_drawn = self.with_link(|link| link.linking.go(client, card))?;
        is_drawn.then_some(())?;
        let viewport = self.viewport();
        let near = self.with_link(|link| {
            let from = (&*key, link.linking.handle_id());
            let pointer = viewport.to_canvas(link.linking.pointer());
            self.with_ports(|cards| {
                let (card, handle) = closest_handle(pointer, cards, from)?;
                Some(port_id(card, handle.id.as_deref(), handle.handle_type))
            })
        })?;
        let seen = port_at(client, near.as_deref());
        // The page showed the canvas where it was when the pointer moved.
        if self.with_link(|link| link.linking.starts_auto_pan())? {
            self.auto_pan_link();
        }
        let may_link = seen.as_ref().is_some_and(|seen| {
            let link = (Rc::clone(&key), Rc::clone(&seen.name.key));
            let is_valid = |events: super::FlowEvents| events.is_valid_connection.call(link);
            seen.takes_links && self.events.get().is_some_and(is_valid)
        });
        let end = LinkEnd {
            is_near: near.is_some(),
            may_link,
            port: seen.as_ref().and_then(|seen| self.find_port(&seen.name)),
        };
        let target = seen.map(|seen| seen.name.key);
        let next = self.with_link(|link| link.linking.end_at(end, target, viewport))?;
        let mut connection = self.connection;
        if connection.peek().as_ref() != Some(&next) {
            connection.set(Some(next));
        }
        Some(())
    }

    fn find_port(&self, name: &PortName) -> Option<FoundPort> {
        let node = self.peek_node(&name.key)?;
        let handle = node.handle(name.handle_type, name.id.as_deref())?;
        Some(FoundPort {
            name: PortName {
                key: Rc::clone(&node.id),
                id: handle.id.clone(),
                handle_type: handle.handle_type,
            },
            handle: handle.clone(),
            card: node.position,
        })
    }

    fn auto_pan_link(&self) {
        let movement = self.with_link(|link| link.linking.auto_pan());
        self.pan_by(movement.unwrap_or_default());
        let this = self.clone();
        let frame = Frame::new(move || this.auto_pan_link());
        let ran = self.with_link(|link| std::mem::replace(&mut link.auto_pan, frame));
        drop(ran);
    }

    fn release_link(&self, event: &web_sys::Event) {
        // Another finger is still down.
        if is_touch(event) && !down_in(event).is_empty() {
            return;
        }
        let ended = self.link.take();
        if let Some(link) = ended.and_then(|ended| ended.linking.into_link()) {
            self.tell(|events| events.on_connect.call(link));
        }
        let mut connection = self.connection;
        if connection.peek().is_some() {
            connection.set(None);
        }
    }
}

/// The port under the pointer, or else the one near it.
fn port_at(client: Point, near: Option<&str>) -> Option<SeenPort> {
    let document = page::document()?;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a place in the window is a small number"
    )]
    let below = document.element_from_point(client.x as f32, client.y as f32);
    let below = below.filter(|below| below.class_list().contains("react-flow__handle"));
    let port = below.or_else(|| {
        let selector = format!(".react-flow__handle[data-id=\"{}\"]", near?);
        document.query_selector(&selector).ok().flatten()
    })?;
    let classes = port.class_list();
    SeenPort::read(
        |name| classes.contains(name),
        port.get_attribute("data-nodeid"),
        port.get_attribute("data-handleid"),
    )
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
    let space = Rc::new(RefCell::new(HeldKey::new("Space")));
    // Cmd on a Mac, and Ctrl elsewhere.
    let is_mac = is_mac_by(web_sys::Navigator::platform);
    let zoom_key = if is_mac { "Meta" } else { "Control" };
    let zoom_key = Rc::new(RefCell::new(HeldKey::new(zoom_key)));
    let press = |name: &'static str| {
        let (flow, renderer, space) = (flow.clone(), renderer.clone(), Rc::clone(&space));
        Listener::bubble(target, name, move |event| {
            flow.press(&event, &renderer, space.borrow().is_held());
        })
    };
    let wheel = {
        let (flow, renderer, key) = (flow.clone(), renderer.clone(), Rc::clone(&zoom_key));
        move |event: web_sys::Event| {
            if let Some(event) = event.dyn_ref() {
                flow.wheel(event, &renderer, key.borrow().is_held());
            }
        }
    };
    let mut listeners = vec![
        press("mousedown"),
        press("touchstart"),
        Listener::bubble(target, "wheel", wheel),
    ];
    if flow.has_touch_screen {
        listeners.extend(flow.finger_listeners(target, Flow::move_canvas, Flow::release_canvas));
    }
    let in_window = page::window().map(|window| {
        let flow = flow.clone();
        let resized = move |_| flow.take_size();
        let mut listeners = vec![Listener::bubble(&window, "resize", resized)];
        listeners.extend(hear(&window, &space));
        listeners.extend(hear(&window, &zoom_key));
        listeners
    });
    listeners.extend(in_window.into_iter().flatten());
    listeners
}

/// Keeps `key` as the keyboard has it.
fn hear(window: &web_sys::Window, key: &Rc<RefCell<HeldKey>>) -> [Listener; 6] {
    let hear = |name: &'static str, does: fn(&mut HeldKey, &web_sys::Event)| {
        let key = Rc::clone(key);
        Listener::bubble(window, name, move |event| {
            does(&mut key.borrow_mut(), &event)
        })
    };
    // Before the canvas hears a press or the wheel.
    let check = |name: &'static str| {
        let key = Rc::clone(key);
        Listener::capture(window, name, move |event| {
            let mut key = key.borrow_mut();
            if key.has_keys() && says_modifiers(&event) {
                key.check(modifiers_of(&event));
            }
        })
    };
    [
        hear("keydown", |key, event| {
            let is_taken = |stroke: KeyStroke| key.press(stroke, key_target_of(event));
            if with_stroke(event, is_taken) == Some(true) {
                event.prevent_default();
            }
        }),
        hear("keyup", |key, event| {
            with_stroke(event, |stroke| key.release(stroke));
        }),
        hear("blur", |key, _| key.forget()),
        hear("contextmenu", |key, _| key.forget()),
        check("pointerdown"),
        check("wheel"),
    ]
}

fn with_stroke<Found>(
    event: &web_sys::Event,
    with: impl FnOnce(KeyStroke) -> Found,
) -> Option<Found> {
    let event = event.dyn_ref::<KeyboardEvent>()?;
    Some(with(KeyStroke {
        key: &event.key(),
        code: &event.code(),
        modifiers: modifiers_of(event),
    }))
}

/// A finger and a pen do not say which modifiers are held.
fn says_modifiers(event: &web_sys::Event) -> bool {
    let kind = js_sys::Reflect::get(event, &JsValue::from("pointerType")).ok();
    let kind = kind.and_then(|kind| kind.as_string());
    kind.is_none_or(|kind| kind == "mouse")
}

/// The mouse, the wheel, the keyboard and a finger say it by the same names.
fn modifiers_of(event: &web_sys::Event) -> Modifiers {
    let is_held =
        |name: &str| js_sys::Reflect::get(event, &JsValue::from(name)) == Ok(JsValue::TRUE);
    Modifiers {
        ctrl: is_held("ctrlKey"),
        meta: is_held("metaKey"),
        shift: is_held("shiftKey"),
        alt: is_held("altKey"),
    }
}

/// What has the keys, also in the shadow of another element.
fn key_target_of(event: &web_sys::Event) -> KeyTarget {
    let first = event.composed_path().get(0).dyn_into::<WebElement>().ok();
    match first {
        Some(element) if is_field(&element) => KeyTarget::Field,
        Some(element) if matches!(element.node_name().as_str(), "BUTTON" | "A") => {
            KeyTarget::Button
        }
        _ => KeyTarget::Other,
    }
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
