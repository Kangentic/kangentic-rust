//! Plays the gestures of `fixtures/gestures.ts` with the plain modules, and compares each step with the library.
//!
//! What the page would do in between is done here by hand, as `gestures` does it.

use std::rc::Rc;

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::js;
use serde::Deserialize;
use serde_json::{Value, json};

use super::dragging::{Dragging, HeldCard};
use super::geometry::{
    CardPorts, HandleBounds, HandleType, Point, Rect, Side, Size, Viewport, Wheel, closest_handle,
};
use super::keys::{HeldKey, KeyStroke, KeyTarget, Modifiers};
use super::linking::{FoundPort, LinkEnd, Linking, SeenPort};
use super::panning::Panning;
use super::pointers::{Area, Pointer, Press};
use super::state::{Connection, PortName};

/// As in `gestures.ts`.
const AREA: Area = Area {
    left: 40.0,
    top: 20.0,
    size: Size {
        width: 1000.0,
        height: 600.0,
    },
};
const THRESHOLD_PX: f64 = 4.0;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

/// As the recording has it: the last digits differ between the two languages.
fn rounded(value: f64) -> f64 {
    js::round(value * 1e6)
}

fn rounded_point(x: f64, y: f64) -> Value {
    json!({ "x": rounded(x), "y": rounded(y) })
}

#[derive(Deserialize)]
struct RecordedPointer {
    finger: Option<i32>,
    client: Point,
}

fn pointers(recorded: &[RecordedPointer]) -> Vec<Pointer> {
    let of_one = |pointer: &RecordedPointer| Pointer {
        finger: pointer.finger,
        client: pointer.client,
    };
    recorded.iter().map(of_one).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedPress {
    button: i16,
    is_ctrl: bool,
    is_space_held: bool,
    is_linking: bool,
    is_on_card: bool,
    is_on_line: bool,
    is_in_nopan: bool,
}

#[test]
fn a_press_takes_hold_of_the_canvas_where_the_library_lets_it() {
    for case in cases("flow-press") {
        let press: RecordedPress = case.argument(0);
        let press = Press {
            button: press.button,
            is_ctrl: press.is_ctrl,
            is_space_held: press.is_space_held,
            is_linking: press.is_linking,
            is_on_card: press.is_on_card,
            is_on_line: press.is_on_line,
            is_in_nopan: press.is_in_nopan,
        };
        case.assert_returns(&press.moves_canvas());
    }
}

#[derive(Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case")]
enum PanStep {
    Press {
        changed: Vec<RecordedPointer>,
        down: Vec<RecordedPointer>,
    },
    Move {
        changed: Vec<RecordedPointer>,
        down: Vec<RecordedPointer>,
    },
    Lift {
        changed: Vec<RecordedPointer>,
    },
    Wheel {
        at: Point,
        turn: Wheel,
    },
    ZoomKey {
        #[serde(rename = "isHeld")]
        is_held: bool,
    },
}

#[test]
fn the_mouse_and_fingers_move_and_zoom_the_canvas() {
    for case in cases("flow-pan") {
        let mut view: Viewport = case.argument(0);
        let steps: Vec<PanStep> = case.argument(1);
        let mut panning = Panning::default();
        let (mut is_dragging, mut is_zoom_key_held) = (false, false);
        let seen = steps.into_iter().map(|step| {
            let mut is_click_taken = false;
            match step {
                PanStep::Press { changed, down } => {
                    panning.press(changed.len(), &pointers(&down), AREA, view);
                }
                PanStep::Move { changed, down } => {
                    let (changed, down) = (pointers(&changed), pointers(&down));
                    let moved = panning.go(&changed, &down, AREA, view.zoom, THRESHOLD_PX);
                    if let Some(moved) = moved {
                        is_dragging |= moved.starts_with_mouse;
                        view = moved.viewport;
                    }
                }
                PanStep::Lift { changed } => {
                    let gone = pointers(&changed);
                    let is_mouse = gone.iter().all(|pointer| pointer.finger.is_none());
                    if panning.lift(&gone, view) == Some(true) && is_mouse {
                        is_dragging = false;
                        is_click_taken = true;
                    }
                }
                PanStep::Wheel { at, turn } => {
                    let next = turn.turned(view, AREA.inside(at), is_zoom_key_held, false);
                    if let Some(next) = next {
                        view = next;
                        panning.grip_again(next);
                    }
                }
                PanStep::ZoomKey { is_held } => is_zoom_key_held = is_held,
            }
            json!({
                "view": ([view.x, view.y, view.zoom].map(rounded)),
                "isDragging": is_dragging,
                "isClickTaken": is_click_taken,
            })
        });
        case.assert_returns(&seen.collect::<Vec<_>>());
    }
}

#[derive(Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case")]
enum CardStep {
    Press {
        changed: Vec<RecordedPointer>,
        down: Vec<RecordedPointer>,
    },
    Move {
        changed: Vec<RecordedPointer>,
        down: Vec<RecordedPointer>,
    },
    Lift {
        changed: Vec<RecordedPointer>,
        #[serde(rename = "isInside")]
        is_inside: bool,
    },
    Fix,
    Free,
    Hide,
    Show,
    Remove,
    Return,
    Frame,
    Place {
        view: Viewport,
    },
    Moved {
        at: Point,
    },
}

/// One card, and the canvas it lies on.
struct Card {
    view: Viewport,
    position: Point,
    is_there: bool,
    is_draggable: bool,
    looks_dragged: bool,
    drag: Option<Dragging>,
    last_place: Option<Point>,
    told: Vec<String>,
    is_click_taken: bool,
}

impl Card {
    fn put(&mut self, position: Option<Point>) {
        if let Some(position) = position.filter(|_| self.is_there) {
            self.position = position;
        }
    }

    fn auto_pan(&mut self) {
        let drag = self.drag.as_mut();
        if let Some(along) = drag.and_then(|drag| drag.auto_pan(self.view.zoom, self.is_there)) {
            self.view = self.view.moved_by(along.movement);
            self.put(along.position);
        }
    }

    fn loosen(&mut self) {
        self.last_place = None;
        // Nobody holds it any longer when the fingers are gone and there is no mouse.
        let drag = self.drag.take();
        self.drag = drag.and_then(|mut drag| drag.loosen().then_some(drag));
    }

    fn go(&mut self, changed: &[Pointer], down: &[Pointer]) {
        let held = self.is_there.then_some(HeldCard {
            position: self.position,
            draggable: self.is_draggable,
        });
        let drag = self.drag.as_mut().filter(|drag| drag.is_held_by(changed));
        let went = drag.zip(down.first()).and_then(|(drag, first)| {
            drag.go(first.client, down.len(), held, self.view, THRESHOLD_PX)
        });
        let Some(went) = went else { return };
        if let Some(movement) = went.along {
            self.view = self.view.moved_by(movement);
        }
        if went.starts {
            self.looks_dragged = true;
            self.told.push("start".to_owned());
        }
        let position = self.drag.as_mut().and_then(|drag| drag.follow(went));
        self.put(position);
    }

    fn lift(&mut self, gone: &[Pointer], is_inside: bool) {
        let lifted = self.drag.as_mut().and_then(|drag| drag.lift(gone));
        let Some(lifted) = lifted else { return };
        self.is_click_taken = lifted.has_moved || lifted.is_loose || !is_inside;
        self.put(lifted.place);
        if let Some(place) = lifted.dropped_at.filter(|_| self.is_there) {
            self.looks_dragged = false;
            let [x, y] = [place.x, place.y].map(rounded);
            self.told.push(format!("stop {x} {y}"));
        }
        if lifted.is_over {
            let ended = self.drag.take().filter(|_| !lifted.is_loose);
            if let Some((_, Some(place))) = ended.map(Dragging::into_parts) {
                self.last_place = Some(place);
            }
        }
    }

    fn take(&mut self, step: CardStep, home: Point) {
        match step {
            CardStep::Press { changed, down } => {
                if let Some(first) = down.first().filter(|_| self.is_draggable) {
                    let held = self.drag.take().map(Dragging::into_parts);
                    let (mut by, place) = held.unwrap_or((Vec::new(), self.last_place));
                    by.extend(changed.iter().map(|pointer| pointer.finger));
                    self.drag = Some(Dragging::new(by, AREA, first.client, self.view, place));
                }
            }
            CardStep::Move { changed, down } => self.go(&pointers(&changed), &pointers(&down)),
            CardStep::Lift { changed, is_inside } => self.lift(&pointers(&changed), is_inside),
            CardStep::Fix => {
                self.is_draggable = false;
                self.loosen();
            }
            CardStep::Free => self.is_draggable = true,
            CardStep::Hide => self.loosen(),
            CardStep::Show => {}
            CardStep::Remove => {
                self.is_there = false;
                self.looks_dragged = false;
                self.loosen();
            }
            CardStep::Return => {
                self.is_there = true;
                self.position = home;
            }
            CardStep::Frame => self.auto_pan(),
            CardStep::Place { view } => self.view = view,
            CardStep::Moved { at } => self.put(Some(at)),
        }
    }
}

#[test]
fn a_card_goes_with_the_pointer_and_the_canvas_with_the_card() {
    for case in cases("flow-drag") {
        let home: Point = case.argument(1);
        let mut card = Card {
            view: case.argument(0),
            position: home,
            is_there: true,
            is_draggable: true,
            looks_dragged: false,
            drag: None,
            last_place: None,
            told: Vec::new(),
            is_click_taken: false,
        };
        let steps: Vec<CardStep> = case.argument(2);
        let seen = steps.into_iter().map(|step| {
            card.is_click_taken = false;
            card.take(step, home);
            let place = rounded_point(card.position.x, card.position.y);
            json!({
                "card": card.is_there.then_some(place),
                "view": rounded_point(card.view.x, card.view.y),
                "told": std::mem::take(&mut card.told),
                "looksDragged": card.looks_dragged,
                "isClickTaken": card.is_click_taken,
            })
        });
        case.assert_returns(&seen.collect::<Vec<_>>());
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedPort {
    card: Rc<str>,
    id: Option<String>,
    r#type: HandleType,
    rect: Rect,
    is_connectable: bool,
    takes_ends: bool,
    is_measured: bool,
}

#[derive(Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case")]
enum LinkStep {
    Move {
        down: Vec<RecordedPointer>,
    },
    Lift {
        changed: Vec<RecordedPointer>,
        down: Vec<RecordedPointer>,
    },
    Frame,
    Remove,
    Card {
        at: Point,
    },
}

struct Canvas {
    view: Viewport,
    /// In the order of the recording, which is the one the library looks through them in.
    cards: Vec<(Rc<str>, Point, Vec<HandleBounds>)>,
    ports: Vec<RecordedPort>,
    refused: Vec<String>,
    linking: Option<Linking>,
    is_auto_panning: bool,
    connection: Option<Connection>,
}

impl Canvas {
    fn place_of(&self, key: &str) -> Option<Point> {
        let card = self.cards.iter().find(|(id, _, _)| &**id == key);
        card.map(|(_, place, _)| *place)
    }

    fn handles_of(ports: &[RecordedPort], key: &str) -> Vec<HandleBounds> {
        let of = |handle_type: HandleType| {
            let ports = ports.iter().filter(move |port| {
                &*port.card == key && port.r#type == handle_type && port.is_measured
            });
            ports.map(|port| HandleBounds {
                id: port.id.clone(),
                handle_type: port.r#type,
                position: match port.r#type {
                    HandleType::Source => Side::Right,
                    HandleType::Target => Side::Left,
                },
                rect: port.rect,
            })
        };
        of(HandleType::Source)
            .chain(of(HandleType::Target))
            .collect()
    }

    /// What `elementFromPoint` and `querySelector` find in the page.
    fn seen_port(&self, client: Point, near: Option<(Rc<str>, HandleBounds)>) -> Option<SeenPort> {
        let point = self.view.to_canvas(AREA.inside(client));
        let is_below = |port: &&RecordedPort| {
            self.place_of(&port.card).is_some_and(|place| {
                let (x, y) = (point.x - place.x, point.y - place.y);
                let rect = port.rect;
                x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
            })
        };
        let is_near = |port: &&RecordedPort| {
            near.as_ref().is_some_and(|(key, handle)| {
                port.card == *key && port.id == handle.id && port.r#type == handle.handle_type
            })
        };
        let port = self.ports.iter().rfind(is_below);
        let port = port.or_else(|| self.ports.iter().find(is_near))?;
        let has_class = |name: &str| match name {
            "connectable" => port.is_connectable,
            "connectableend" => port.takes_ends,
            name => port.r#type.as_str() == name,
        };
        SeenPort::read(has_class, Some(port.card.to_string()), port.id.clone())
    }

    fn find_port(&self, name: &PortName) -> Option<FoundPort> {
        let (key, place, handles) = self.cards.iter().find(|(key, _, _)| *key == name.key)?;
        let mut of_type = handles
            .iter()
            .filter(|handle| handle.handle_type == name.handle_type);
        let handle = match &name.id {
            Some(_) => of_type.find(|handle| handle.id == name.id),
            None => of_type.next(),
        }?;
        Some(FoundPort {
            name: PortName {
                key: Rc::clone(key),
                id: handle.id.clone(),
                handle_type: handle.handle_type,
            },
            handle: handle.clone(),
            card: *place,
        })
    }

    fn auto_pan(&mut self) {
        if let Some(linking) = self.linking.as_ref().filter(|_| self.is_auto_panning) {
            self.view = self.view.moved_by(linking.auto_pan());
        }
    }

    fn draw(&mut self, client: Point) {
        let Some(mut linking) = self.linking.take() else {
            return;
        };
        if linking.go(client, self.place_of(linking.key())) {
            let viewport = self.view;
            let cards = self.cards.iter().map(|(key, place, handles)| CardPorts {
                key,
                rect: Rect {
                    x: place.x,
                    y: place.y,
                    width: 200.0,
                    height: 100.0,
                },
                handles,
            });
            let from = (&**linking.key(), linking.handle_id());
            let near = closest_handle(viewport.to_canvas(linking.pointer()), cards, from);
            let near = near.map(|(key, handle)| (Rc::from(key), handle.clone()));
            let is_near = near.is_some();
            let seen = self.seen_port(client, near);
            let is_refused = |key: &str| self.refused.iter().any(|refused| refused == key);
            let end = LinkEnd {
                is_near,
                may_link: seen
                    .as_ref()
                    .is_some_and(|seen| seen.takes_links && !is_refused(&seen.name.key)),
                port: seen.as_ref().and_then(|seen| self.find_port(&seen.name)),
            };
            let target = seen.map(|seen| seen.name.key);
            self.connection = Some(linking.end_at(end, target, viewport));
            let starts = linking.starts_auto_pan();
            self.linking = Some(linking);
            if starts {
                self.is_auto_panning = true;
                self.auto_pan();
            }
        } else {
            self.linking = Some(linking);
        }
    }

    fn shown_link(&self) -> Option<Value> {
        self.connection.as_ref().map(|link| {
            let end = link.to.as_ref();
            json!({
                "from": rounded_point(link.from_point.x, link.from_point.y),
                "pointer": rounded_point(link.pointer.x, link.pointer.y),
                "to": rounded_point(link.to_point.x, link.to_point.y),
                "side": link.to_side,
                "end": end.map(|end| json!([&*end.key, end.id, end.handle_type])),
                "isValid": link.is_valid,
            })
        })
    }
}

#[test]
fn a_link_ends_at_the_port_the_library_picks() {
    for case in cases("flow-link") {
        let places: Vec<(String, Point)> = case
            .argument::<serde_json::Map<String, Value>>(1)
            .into_iter()
            .filter_map(|(key, place)| Some((key, serde_json::from_value(place).ok()?)))
            .collect();
        let ports: Vec<RecordedPort> = case.argument(2);
        let cards: Vec<_> = places
            .into_iter()
            .map(|(key, place)| (Rc::from(&*key), place, Canvas::handles_of(&ports, &key)))
            .collect();
        let mut canvas = Canvas {
            view: case.argument(0),
            cards,
            ports,
            refused: case.argument(3),
            linking: None,
            is_auto_panning: false,
            connection: None,
        };
        let pressed: Vec<RecordedPointer> = case
            .raw_argument(4)
            .and_then(|pressed| serde_json::from_value(pressed.get("down")?.clone()).ok())
            .unwrap_or_default();
        let from = PortName {
            key: Rc::from("a"),
            id: case.argument(5),
            handle_type: HandleType::Source,
        };
        let (port, first) = (canvas.find_port(&from), pressed.first());
        canvas.linking = port.zip(first).map(|(port, first)| {
            Linking::new(port.name.key, port.handle, port.card, AREA, first.client)
        });
        let steps: Vec<LinkStep> = case.argument(6);
        let seen = steps.into_iter().map(|step| {
            let mut told = Vec::new();
            match step {
                LinkStep::Move { down } => {
                    if let Some(first) = down.first() {
                        canvas.draw(first.client);
                    }
                }
                LinkStep::Lift { changed, down } => {
                    let is_mouse = changed.iter().all(|pointer| pointer.finger.is_none());
                    if is_mouse || down.is_empty() {
                        canvas.connection = None;
                        let link = canvas.linking.take().and_then(Linking::into_link);
                        told.extend(link.map(|(from, to)| format!("{from} {to}")));
                    }
                }
                LinkStep::Frame => canvas.auto_pan(),
                LinkStep::Remove => canvas.cards.retain(|(key, _, _)| &**key != "a"),
                LinkStep::Card { at } => {
                    if let Some(card) = canvas.cards.iter_mut().find(|card| &*card.0 == "a") {
                        card.1 = at;
                    }
                }
            }
            json!({
                "view": rounded_point(canvas.view.x, canvas.view.y),
                "told": told,
                "link": canvas.shown_link(),
            })
        });
        case.assert_returns(&seen.collect::<Vec<_>>());
    }
}

#[derive(Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the four modifiers of an event"
)]
struct RecordedModifiers {
    ctrl: bool,
    meta: bool,
    shift: bool,
    alt: bool,
}

impl From<RecordedModifiers> for Modifiers {
    fn from(recorded: RecordedModifiers) -> Self {
        Self {
            ctrl: recorded.ctrl,
            meta: recorded.meta,
            shift: recorded.shift,
            alt: recorded.alt,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case")]
enum KeyEvent {
    Down {
        key: String,
        code: String,
        modifiers: RecordedModifiers,
        target: String,
    },
    Up {
        key: String,
        code: String,
        modifiers: RecordedModifiers,
    },
    Pointer {
        modifiers: RecordedModifiers,
    },
    Forget,
}

#[test]
fn a_key_is_held_when_it_came_down_alone() {
    for case in cases("flow-keys") {
        let watched: String = case.argument(0);
        let events: Vec<KeyEvent> = case.argument(1);
        // One per case of a small recording.
        let mut held = HeldKey::new(watched.leak());
        let seen = events.into_iter().map(|event| {
            let mut is_prevented = false;
            match event {
                KeyEvent::Down {
                    key,
                    code,
                    modifiers,
                    target,
                } => {
                    let stroke = KeyStroke {
                        key: &key,
                        code: &code,
                        modifiers: modifiers.into(),
                    };
                    let target = match &*target {
                        "field" => KeyTarget::Field,
                        "button" => KeyTarget::Button,
                        _ => KeyTarget::Other,
                    };
                    is_prevented = held.press(stroke, target);
                }
                KeyEvent::Up {
                    key,
                    code,
                    modifiers,
                } => held.release(KeyStroke {
                    key: &key,
                    code: &code,
                    modifiers: modifiers.into(),
                }),
                KeyEvent::Pointer { modifiers } => {
                    if held.has_keys() {
                        held.check(modifiers.into());
                    }
                }
                KeyEvent::Forget => held.forget(),
            }
            json!({ "isHeld": held.is_held(), "isPrevented": is_prevented })
        });
        case.assert_returns(&seen.collect::<Vec<_>>());
    }
}
