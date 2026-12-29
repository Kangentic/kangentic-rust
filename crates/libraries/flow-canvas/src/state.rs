//! What the canvas holds: its cards, where it is on the screen, and the link that is being drawn.
//!
//! The cards are one signal, which only the list of cards and the lines read, so a moving card draws itself, its
//! lines and nothing else. Where the canvas is goes straight to the page, because a pan changes no component.

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_page::faults::Faults;
use kangentic_page::page::{self, ElementRef, Frame, Listener};
use kangentic_shared_types::Number;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use super::geometry::{
    CardPorts, Glide, HandleBounds, HandleType, MAX_ZOOM, MIN_ZOOM, Point, Rect, Side, Size,
    Viewport, bounds_of, ease_in_out, is_in_view, viewport_for_bounds,
};
use super::gestures::{CardHold, LinkHold, SwallowedClick, has_touch_screen};
use super::panning::Panning;
use super::touches::TouchesEnded;

/// The room around the cards when all of them are shown, in percent of the canvas.
const FIT_PADDING_PERCENT: f64 = 6.5;
/// Showing all cards makes none larger than it is.
const FIT_MAX_ZOOM: f64 = 1.0;
/// What the original takes for a canvas without a size.
const FALLBACK_LENGTH: f64 = 500.0;

/// The size and the ports of a card, as the page has them.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredCard {
    pub size: Size,
    /// Those a link starts at first.
    pub handles: Vec<HandleBounds>,
}

/// What a card measured. A clone is the same one, and only the same one is equal, so two are compared at once.
#[derive(Debug, Clone)]
pub struct Measured(Rc<MeasuredCard>);

impl Measured {
    #[must_use]
    pub fn new(card: MeasuredCard) -> Self {
        Self(Rc::new(card))
    }
}

impl PartialEq for Measured {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for Measured {
    type Target = MeasuredCard;

    fn deref(&self) -> &MeasuredCard {
        &self.0
    }
}

/// A card on the canvas. `Data` is what it shows. It is compared at every change of a card, so it should be quick
/// to compare.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowNode<Data> {
    pub id: Rc<str>,
    pub position: Point,
    pub selected: bool,
    pub hidden: bool,
    pub draggable: bool,
    pub data: Data,
    /// `None` until the card was drawn.
    pub measured: Option<Measured>,
    pub dragging: bool,
}

impl<Data> FlowNode<Data> {
    /// A card without a size yet has none here either.
    #[must_use]
    pub fn rect(&self) -> Rect {
        let size = self.measured.as_ref().map(|measured| measured.size);
        Rect {
            x: self.position.x,
            y: self.position.y,
            width: size.map_or(0.0, |size| size.width),
            height: size.map_or(0.0, |size| size.height),
        }
    }

    pub(super) fn handles(&self) -> &[HandleBounds] {
        self.measured
            .as_ref()
            .map_or(&[], |measured| measured.handles.as_slice())
    }

    /// The first port of this kind, or the one with this id.
    pub(super) fn handle(
        &self,
        handle_type: HandleType,
        id: Option<&str>,
    ) -> Option<&HandleBounds> {
        let mut handles = self
            .handles()
            .iter()
            .filter(|handle| handle.handle_type == handle_type);
        match id {
            Some(id) => handles.find(|handle| handle.id.as_deref() == Some(id)),
            None => handles.next(),
        }
    }
}

/// A line between two cards. `Data` is what it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowEdge<Data> {
    pub id: String,
    /// What a screen reader says of it.
    pub label: Option<String>,
    pub source: Rc<str>,
    pub target: Rc<str>,
    pub hidden: bool,
    /// A class of the caller's own.
    pub class: Option<&'static str>,
    pub data: Data,
}

/// A port, by its card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortName {
    pub key: Rc<str>,
    pub id: Option<String>,
    pub handle_type: HandleType,
}

/// A link that is being drawn. It always starts where a card gives one.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub from: PortName,
    /// On the canvas.
    pub from_point: Point,
    pub from_side: Side,
    /// Where the pointer is in the canvas, on the screen.
    pub pointer: Point,
    /// Where the line ends, on the screen: the pointer, or the port it snaps to.
    pub to_point: Point,
    pub to_side: Side,
    /// The port it would end at, whether it may or not.
    pub to: Option<PortName>,
    /// `None` away from every port.
    pub is_valid: Option<bool>,
}

/// What the canvas tells the page around it.
#[derive(Clone, Copy, PartialEq)]
pub struct FlowEvents {
    pub on_node_click: Callback<Rc<str>>,
    pub on_node_double_click: Callback<Rc<str>>,
    /// With the place of the pointer in the window.
    pub on_node_context_menu: Callback<(Rc<str>, Point)>,
    pub on_pane_click: Callback<()>,
    pub on_drag_start: Callback<()>,
    /// Where the card is now.
    pub on_drag_stop: Callback<(Rc<str>, Point)>,
    /// From the first card to the second.
    pub on_connect: Callback<(Rc<str>, Rc<str>)>,
    pub is_valid_connection: Callback<(Rc<str>, Rc<str>), bool>,
    /// The new heights of cards.
    pub on_measured: Callback<Vec<(Rc<str>, f64)>>,
}

/// What the canvas holds. Only the canvas itself reads and changes it.
pub struct FlowState<Data: 'static> {
    pub(super) nodes: Signal<Vec<FlowNode<Data>>>,
    /// How far a pointer goes before it drags a card or the canvas.
    pub(super) drag_threshold_px: f64,
    pub(super) connection: Signal<Option<Connection>>,
    /// Goes up when the canvas moves under a link that is being drawn.
    pub(super) moved_under_link: Signal<u32>,
    pub(super) is_panning: Signal<bool>,
    /// A link was let go on the empty canvas, so the click that follows picks nothing.
    pub(super) link_ended_on_pane: Cell<bool>,
    /// What a screen reader is told of a card the arrow keys moved.
    pub(super) announcement: Signal<String>,
    pub(super) events: Cell<Option<FlowEvents>>,
    faults: Faults,
    pub(super) viewport: Cell<Viewport>,
    pub(super) size: Cell<Size>,
    /// `.react-flow`
    pub(super) root: ElementRef,
    /// `.react-flow__renderer`, which hears the presses and the wheel.
    pub(super) renderer: ElementRef,
    /// `.react-flow__viewport`
    pub(super) layer: ElementRef,
    pub(super) background: ElementRef,
    /// Cards that were put in the page and not measured since.
    pub(super) unmeasured: RefCell<HashSet<Rc<str>>>,
    /// Until the next frame, when the canvas is to glide to all cards.
    fit_to_come: RefCell<Option<Frame>>,
    /// The glide that begins with the next frame. The one before goes on until then.
    next_glide: RefCell<Option<Frame>>,
    gliding: RefCell<Option<Frame>>,
    /// The cards are shown all together as soon as one of them was measured.
    is_fit_waiting: Cell<bool>,
    pub(super) panning: RefCell<Panning>,
    /// Hears the mouse while it holds the canvas.
    pub(super) mouse_on_canvas: RefCell<Vec<Listener>>,
    /// More than one only while fingers are on more than one card.
    pub(super) card_holds: RefCell<Vec<CardHold>>,
    /// Where the last drag of each card left it.
    pub(super) last_places: RefCell<HashMap<Rc<str>, Point>>,
    /// When a finger was last lifted from the canvas, and from each card. Each counts by itself.
    pub(super) touches_ended: TouchesEnded,
    pub(super) has_touch_screen: bool,
    pub(super) link: RefCell<Option<LinkHold>>,
    pub(super) swallowed_click: RefCell<Option<SwallowedClick>>,
}

/// The canvas. A clone is the same one.
pub struct Flow<Data: 'static>(Rc<FlowState<Data>>);

impl<Data> Clone for Flow<Data> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Data> PartialEq for Flow<Data> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<Data> Deref for Flow<Data> {
    type Target = FlowState<Data>;

    fn deref(&self) -> &FlowState<Data> {
        &self.0
    }
}

impl<Data: Clone + PartialEq + 'static> Flow<Data> {
    /// Makes the canvas of the component that is being drawn. A pointer drags after it went `drag_threshold_px`.
    #[must_use]
    pub fn new(nodes: Vec<FlowNode<Data>>, drag_threshold_px: f64) -> Self {
        Self(Rc::new(FlowState {
            nodes: Signal::new(nodes),
            drag_threshold_px,
            connection: Signal::new(None),
            moved_under_link: Signal::new(0),
            is_panning: Signal::new(false),
            link_ended_on_pane: Cell::new(false),
            announcement: Signal::new(String::new()),
            events: Cell::new(None),
            faults: Faults::here(),
            viewport: Cell::default(),
            size: Cell::new(Size {
                width: 0.0,
                height: 0.0,
            }),
            root: ElementRef::default(),
            renderer: ElementRef::default(),
            layer: ElementRef::default(),
            background: ElementRef::default(),
            unmeasured: RefCell::default(),
            fit_to_come: RefCell::default(),
            next_glide: RefCell::default(),
            gliding: RefCell::default(),
            is_fit_waiting: Cell::default(),
            panning: RefCell::default(),
            mouse_on_canvas: RefCell::default(),
            card_holds: RefCell::default(),
            last_places: RefCell::default(),
            touches_ended: TouchesEnded::default(),
            has_touch_screen: has_touch_screen(),
            link: RefCell::default(),
            swallowed_click: RefCell::default(),
        }))
    }

    /// Tells `events` what happens from now on.
    pub fn hear(&self, events: FlowEvents) {
        self.events.set(Some(events));
    }

    /// Lets go of everything the page would still call back.
    pub(super) fn end(&self) {
        self.stop_gliding();
        self.panning.borrow_mut().end();
        let holds = (self.mouse_on_canvas.take(), self.card_holds.take());
        let link = (self.link.take(), self.fit_to_come.take());
        let click = self.swallowed_click.take();
        self.last_places.take();
        drop((holds, link, click));
    }

    /// Tells the page around the canvas, once it listens.
    pub(super) fn tell(&self, tell: impl FnOnce(FlowEvents)) {
        if let Some(events) = self.events.get() {
            tell(events);
        }
    }

    // The cards.

    /// The cards as they are now. What is drawn from them is not drawn again when they change.
    #[must_use]
    pub fn peek_nodes(&self) -> Vec<FlowNode<Data>> {
        self.nodes.peek().clone()
    }

    pub(super) fn peek_node(&self, id: &str) -> Option<FlowNode<Data>> {
        self.with_node(id, FlowNode::clone)
    }

    pub(super) fn with_node<Found>(
        &self,
        id: &str,
        with: impl FnOnce(&FlowNode<Data>) -> Found,
    ) -> Option<Found> {
        let nodes = self.nodes.peek();
        nodes.iter().find(|node| &*node.id == id).map(with)
    }

    #[must_use]
    pub fn position_of(&self, id: &str) -> Option<Point> {
        self.with_node(id, |node| node.position)
    }

    /// Changes the cards, and tells nobody when nothing is another.
    pub fn change_nodes(&self, change: impl FnOnce(&[FlowNode<Data>]) -> Vec<FlowNode<Data>>) {
        let next = change(&self.nodes.peek());
        if *self.nodes.peek() != next {
            let mut nodes = self.nodes;
            nodes.set(next);
            self.loosen_cards();
        }
    }

    pub(super) fn change_node(&self, id: &str, change: impl FnOnce(&mut FlowNode<Data>)) {
        let mut nodes = self.nodes;
        let place = nodes.peek().iter().position(|node| &*node.id == id);
        if let Some(place) = place
            && let Some(node) = nodes.write().get_mut(place)
        {
            change(node);
        }
    }

    /// Whether every card that shows was measured. Read in a component, it draws that again when it changes.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        let nodes = self.nodes.read();
        let is_known = |node: &FlowNode<Data>| node.hidden || node.measured.is_some();
        !nodes.is_empty() && nodes.iter().all(is_known)
    }

    /// The card a link is being drawn from. Read in a component, like [`is_initialized`](Self::is_initialized).
    #[must_use]
    pub fn linking_from(&self) -> Option<Rc<str>> {
        let connection = self.connection.read();
        connection
            .as_ref()
            .map(|connection| Rc::clone(&connection.from.key))
    }

    #[must_use]
    pub fn connection(&self) -> Option<Connection> {
        self.connection.read().clone()
    }

    /// Takes in the size and the ports of cards that were drawn or changed their size.
    pub(super) fn measure(&self, elements: &[WebElement]) {
        let zoom = self.viewport.get().zoom;
        // One that is hidden or taken away was let go by the page already, or measures nothing.
        let of_one = |element: &WebElement| {
            let html = element.dyn_ref::<HtmlElement>()?;
            let Some(id) = element.get_attribute("data-id") else {
                // Its links have nowhere to go, and the canvas never fits all cards.
                self.faults.tell("flow_canvas", "card_without_name");
                return None;
            };
            let size = Size {
                width: f64::from(html.offset_width()),
                height: f64::from(html.offset_height()),
            };
            let nodes = self.nodes.peek();
            let node = nodes.iter().find(|node| *node.id == *id)?;
            if size.width == 0.0 || size.height == 0.0 {
                return None;
            }
            let is_new = self.unmeasured.borrow_mut().remove(&*id);
            let is_other = node.measured.as_ref().map(|measured| measured.size) != Some(size);
            (is_new || is_other).then(|| {
                let handles = handles_of(element, zoom);
                let measured = Measured::new(MeasuredCard { size, handles });
                (Rc::clone(&node.id), measured, is_other)
            })
        };
        let found: Vec<(Rc<str>, Measured, bool)> = elements.iter().filter_map(of_one).collect();
        if found.is_empty() {
            return;
        }
        let heights: Vec<(Rc<str>, f64)> = found
            .iter()
            .filter(|(_, _, is_other)| *is_other)
            .map(|(id, measured, _)| (Rc::clone(id), measured.size.height))
            .collect();
        for (id, measured, _) in found {
            self.change_node(&id, |node| node.measured = Some(measured));
        }
        if self.is_fit_waiting.take() {
            self.fit_view(0.0);
        }
        if !heights.is_empty() {
            self.tell(|events| events.on_measured.call(heights));
        }
    }

    /// Calls `with` with the cards a link can end at.
    pub(super) fn with_ports<Found>(
        &self,
        with: impl FnOnce(&mut dyn Iterator<Item = CardPorts>) -> Found,
    ) -> Found {
        let nodes = self.nodes.peek();
        let mut ports = nodes.iter().map(|node| CardPorts {
            key: &node.id,
            rect: node.rect(),
            handles: node.handles(),
        });
        with(&mut ports)
    }

    // Where the canvas is.

    #[must_use]
    pub fn viewport(&self) -> Viewport {
        self.viewport.get()
    }

    pub(super) fn take_size(&self) {
        let renderer = self.renderer.get();
        let renderer = renderer.and_then(|renderer| renderer.dyn_into::<HtmlElement>().ok());
        // Without a box nothing around it is shown, and it keeps the size it had.
        let shown = renderer.filter(|renderer| renderer.get_client_rects().length() > 0);
        if let Some(renderer) = shown {
            self.size.set(Size {
                width: length_of(renderer.offset_width()),
                height: length_of(renderer.offset_height()),
            });
        }
    }

    /// Puts the canvas somewhere at once. What was moving it stops.
    pub(super) fn place(&self, viewport: Viewport) {
        self.stop_gliding();
        self.show(viewport);
    }

    /// Tells an element that is new in the page where the canvas is.
    pub(super) fn show_again(&self) {
        self.draw_at(self.viewport.get());
    }

    fn show(&self, viewport: Viewport) {
        self.draw_at(viewport);
        self.panning.borrow_mut().grip_again(viewport);
    }

    pub(super) fn draw_at(&self, viewport: Viewport) {
        if ![viewport.x, viewport.y, viewport.zoom]
            .iter()
            .all(|part| part.is_finite())
        {
            self.faults.tell("flow_canvas", "place_not_finite");
        }
        self.viewport.set(viewport);
        if let Some(layer) = self.layer.get() {
            set(Some(&layer), "style", &layer_style(viewport));
        }
        if let Some(background) = self.background.get() {
            let dots = Dots::at(viewport);
            set(Some(&background), "x", &dots.x);
            set(Some(&background), "y", &dots.y);
            set(Some(&background), "width", &dots.gap);
            set(Some(&background), "height", &dots.gap);
            set(Some(&background), "patternTransform", &dots.transform);
            let dot = background.first_element_child();
            for name in ["cx", "cy", "r"] {
                set(dot.as_ref(), name, &dots.radius);
            }
        }
        if self.connection.peek().is_some() {
            let mut moved = self.moved_under_link;
            moved += 1;
        }
    }

    pub(super) fn stop_gliding(&self) {
        let glides = (self.gliding.take(), self.next_glide.take());
        drop(glides);
    }

    /// Moves the canvas until every card shows. Nothing happens before the cards were measured.
    pub fn fit_view(&self, duration_ms: f64) {
        let before = self.fit_to_come.take();
        drop(before);
        if duration_ms <= 0.0 {
            // The library does this with the next frame.
            if let Some(to) = self.fitted() {
                self.place(to);
            }
            return;
        }
        let this = self.clone();
        self.fit_to_come.replace(Frame::new(move || {
            let ran = this.fit_to_come.take();
            if let Some(to) = this.fitted() {
                this.glide_to(to, duration_ms);
            }
            drop(ran);
        }));
    }

    /// Shows all cards at once, or when the next card was measured while one has no size yet.
    pub fn fit_when_measured(&self) {
        let is_measured = |node: &FlowNode<Data>| node.hidden || node.measured.is_some();
        let are_measured = self.nodes.peek().iter().all(is_measured);
        self.is_fit_waiting.set(!are_measured);
        if are_measured {
            self.fit_view(0.0);
        }
    }

    /// Where the canvas shows every card.
    fn fitted(&self) -> Option<Viewport> {
        let nodes = self.nodes.peek();
        let shown = nodes
            .iter()
            .filter(|node| !node.hidden && node.measured.is_some());
        let bounds = bounds_of(shown.map(FlowNode::rect))?;
        Some(viewport_for_bounds(
            bounds,
            self.size.get(),
            MIN_ZOOM,
            FIT_MAX_ZOOM.min(MAX_ZOOM),
            FIT_PADDING_PERCENT,
        ))
    }

    /// Glides from where the canvas is with the next frame. What moves it until then goes on.
    fn glide_to(&self, to: Viewport, duration_ms: f64) {
        let (this, started_at) = (self.clone(), page::now());
        self.next_glide.replace(Frame::new(move || {
            let ran = this.next_glide.take();
            this.stop_gliding();
            let glide = Glide::new(this.viewport.get(), to, this.size.get());
            this.glide(glide, started_at, duration_ms);
            drop(ran);
        }));
    }

    fn glide(&self, glide: Glide, started_at: f64, duration_ms: f64) {
        let time = ((page::now() - started_at) / duration_ms).min(1.0);
        self.show(glide.at(ease_in_out(time)));
        if time < 1.0 {
            let this = self.clone();
            self.gliding.replace(Frame::new(move || {
                let ran = this.gliding.take();
                this.glide(glide, started_at, duration_ms);
                drop(ran);
            }));
        }
    }

    /// Moves the canvas until a card is in its middle, when nothing of the card shows.
    pub(super) fn bring_into_view(&self, id: &str) {
        let (viewport, size) = (self.viewport.get(), self.size.get());
        let rect = self.with_node(id, FlowNode::rect);
        if let Some(rect) = rect.filter(|rect| !is_in_view(*rect, viewport, size)) {
            let screen = Point {
                x: size.width / 2.0,
                y: size.height / 2.0,
            };
            let card = Point {
                x: rect.x + rect.width / 2.0,
                y: rect.y + rect.height / 2.0,
            };
            self.place(Viewport::holding(viewport.zoom, screen, card));
        }
    }
}

fn length_of(length: i32) -> f64 {
    if length == 0 {
        FALLBACK_LENGTH
    } else {
        f64::from(length)
    }
}

fn set(element: Option<&WebElement>, name: &str, value: &str) {
    // Fails only for a name that is none.
    let _ = element.map(|element| element.set_attribute(name, value));
}

pub(super) fn layer_style(viewport: Viewport) -> String {
    format!("transform: {};", viewport.css_transform())
}

/// The pattern behind the cards.
pub(super) struct Dots {
    pub x: String,
    pub y: String,
    pub gap: String,
    pub radius: String,
    pub transform: String,
}

impl Dots {
    const GAP: f64 = 20.0;
    const SIZE: f64 = 1.2;

    pub fn at(viewport: Viewport) -> Self {
        let text = |value: f64| Number::new(value).to_string();
        let gap = Self::GAP * viewport.zoom;
        let middle = text(-(gap / 2.0));
        Self {
            x: text(viewport.x % gap),
            y: text(viewport.y % gap),
            gap: text(gap),
            radius: text(Self::SIZE * viewport.zoom / 2.0),
            transform: format!("translate({middle},{middle})"),
        }
    }
}

fn handles_of(card: &WebElement, zoom: f64) -> Vec<HandleBounds> {
    let place = card.get_bounding_client_rect();
    let of_type = |handle_type: HandleType, selector: &str| {
        let handles = page::all_in(card, selector).into_iter();
        handles
            .filter_map(move |handle| Some((handle_type, handle.dyn_into::<HtmlElement>().ok()?)))
    };
    let all = of_type(HandleType::Source, ".source").chain(of_type(HandleType::Target, ".target"));
    let bounds = all.map(|(handle_type, handle)| {
        let rect = handle.get_bounding_client_rect();
        let is_right =
            handle.get_attribute("data-handlepos").as_deref() == Some(Side::Right.as_str());
        HandleBounds {
            id: handle.get_attribute("data-handleid"),
            handle_type,
            position: if is_right { Side::Right } else { Side::Left },
            rect: Rect {
                x: (rect.left() - place.left()) / zoom,
                y: (rect.top() - place.top()) / zoom,
                width: f64::from(handle.offset_width()),
                height: f64::from(handle.offset_height()),
            },
        }
    });
    bounds.collect()
}

/// The cards after they were read again. One that shows the same by `is_same` stays the same card, and each keeps
/// what it measured.
#[must_use]
pub fn reseeded<Data: Clone>(
    current: &[FlowNode<Data>],
    derived: &[FlowNode<Data>],
    is_same: impl Fn(&Data, &Data) -> bool,
) -> Vec<FlowNode<Data>> {
    let next = derived.iter().map(|node| {
        let Some(before) = current.iter().find(|before| before.id == node.id) else {
            return node.clone();
        };
        let data = if is_same(&before.data, &node.data) {
            before.data.clone()
        } else {
            node.data.clone()
        };
        FlowNode {
            data,
            measured: before.measured.clone(),
            dragging: before.dragging,
            ..node.clone()
        }
    });
    next.collect()
}
