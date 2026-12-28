//! What the canvas holds: its cards, where it is on the screen, and the link that is being drawn.
//!
//! The cards are one signal, which only the list of cards and the lines read, so a moving card draws itself, its
//! lines and nothing else. Where the canvas is goes straight to the page, because a pan changes no component.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{Number, WorkflowBoardEnds};
use kangentic_ui_common::page::{self, ElementRef, Frame};
use kangentic_ui_stores_board::Shared;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use super::geometry::{
    CardPorts, Glide, HandleBounds, HandleType, MAX_ZOOM, MIN_ZOOM, Rect, Side, Size, Viewport,
    bounds_of, ease_in_out, is_in_view, viewport_for_bounds,
};
use super::gestures::{CanvasHold, CardHold, LinkHold, SwallowedClick, has_touch_screen};
use super::touches::TouchesEnded;
use crate::workflow_layout::Point;
use crate::workflow_task_node::WorkflowNodeData;

/// The room around the cards when all of them are shown, in percent of the canvas.
const FIT_PADDING_PERCENT: f64 = 6.5;
/// Showing all cards makes none larger than it is.
const FIT_MAX_ZOOM: f64 = 1.0;
/// What the original takes for a canvas without a size.
const FALLBACK_LENGTH: f64 = 500.0;

/// What a card shows. The same one as long as nothing it shows has changed.
pub type NodeData = Shared<WorkflowNodeData>;

/// The size and the ports of a card, as the page has them.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredCard {
    pub size: Size,
    /// Those a link starts at first.
    pub handles: Vec<HandleBounds>,
}

pub type Measured = Shared<MeasuredCard>;

/// A card on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowNode {
    pub id: Rc<str>,
    pub position: Point,
    pub selected: bool,
    pub hidden: bool,
    pub draggable: bool,
    pub data: NodeData,
    /// `None` until the card was drawn.
    pub measured: Option<Measured>,
    pub dragging: bool,
}

impl FlowNode {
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

/// How a line stands to the card that is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowLinkRelation {
    Blocker,
    Dependent,
    Muted,
}

/// A line between two cards.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowEdge {
    pub id: String,
    /// What a screen reader says of it.
    pub label: Option<String>,
    pub source: Rc<str>,
    pub target: Rc<str>,
    pub hidden: bool,
    pub is_arranging: bool,
    pub waypoints: Vec<Point>,
    pub satisfied: bool,
    pub relation: Option<WorkflowLinkRelation>,
    pub fresh: bool,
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
pub struct FlowState {
    pub(super) nodes: Signal<Vec<FlowNode>>,
    pub(super) connection: Signal<Option<Connection>>,
    /// Goes up when the canvas moves under a link that is being drawn.
    pub(super) moved_under_link: Signal<u32>,
    pub(super) is_panning: Signal<bool>,
    /// A link was let go on the empty canvas, so the click that follows picks nothing.
    pub(super) link_ended_on_pane: Cell<bool>,
    /// What a screen reader is told of a card the arrow keys moved.
    pub(super) announcement: Signal<String>,
    pub(super) events: Cell<Option<FlowEvents>>,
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
    gliding: RefCell<Option<Frame>>,
    /// The cards are shown all together as soon as one of them was measured.
    is_fit_waiting: Cell<bool>,
    pub(super) canvas_hold: RefCell<Option<CanvasHold>>,
    /// More than one only while fingers are on more than one card.
    pub(super) card_holds: RefCell<Vec<CardHold>>,
    /// When a finger was last lifted from the canvas, and from each card. Each counts by itself.
    pub(super) touches_ended: TouchesEnded,
    pub(super) has_touch_screen: bool,
    pub(super) link: RefCell<Option<LinkHold>>,
    pub(super) swallowed_click: RefCell<Option<SwallowedClick>>,
}

/// The canvas. A clone is the same one.
#[derive(Clone)]
pub struct Flow(Rc<FlowState>);

impl PartialEq for Flow {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for Flow {
    type Target = FlowState;

    fn deref(&self) -> &FlowState {
        &self.0
    }
}

impl Flow {
    /// Makes the canvas of the component that is being drawn.
    #[must_use]
    pub fn new(nodes: Vec<FlowNode>) -> Self {
        Self(Rc::new(FlowState {
            nodes: Signal::new(nodes),
            connection: Signal::new(None),
            moved_under_link: Signal::new(0),
            is_panning: Signal::new(false),
            link_ended_on_pane: Cell::new(false),
            announcement: Signal::new(String::new()),
            events: Cell::new(None),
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
            gliding: RefCell::default(),
            is_fit_waiting: Cell::default(),
            canvas_hold: RefCell::default(),
            card_holds: RefCell::default(),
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
        let holds = (self.canvas_hold.take(), self.card_holds.take());
        let link = self.link.take();
        let click = self.swallowed_click.take();
        drop((holds, link, click));
    }

    // The cards.

    /// The cards as they are now. What is drawn from them is not drawn again when they change.
    #[must_use]
    pub fn peek_nodes(&self) -> Vec<FlowNode> {
        self.nodes.peek().clone()
    }

    pub(super) fn peek_node(&self, id: &str) -> Option<FlowNode> {
        self.nodes
            .peek()
            .iter()
            .find(|node| &*node.id == id)
            .cloned()
    }

    #[must_use]
    pub fn position_of(&self, id: &str) -> Option<Point> {
        self.peek_node(id).map(|node| node.position)
    }

    /// Changes the cards, and tells nobody when nothing is another.
    pub fn change_nodes(&self, change: impl FnOnce(&[FlowNode]) -> Vec<FlowNode>) {
        let next = change(&self.nodes.peek());
        if *self.nodes.peek() != next {
            let mut nodes = self.nodes;
            nodes.set(next);
        }
    }

    pub(super) fn change_node(&self, id: &str, change: impl FnOnce(&mut FlowNode)) {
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
        let is_known = |node: &FlowNode| node.hidden || node.measured.is_some();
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
        let mut found: Vec<(Rc<str>, Measured, bool)> = Vec::new();
        {
            let nodes = self.nodes.peek();
            for element in elements.iter().filter(|element| element.is_connected()) {
                let id = element.get_attribute("data-id").unwrap_or_default();
                let node = nodes.iter().find(|node| *node.id == *id && !node.hidden);
                let (Some(node), Some(html)) = (node, element.dyn_ref::<HtmlElement>()) else {
                    continue;
                };
                let size = Size {
                    width: f64::from(html.offset_width()),
                    height: f64::from(html.offset_height()),
                };
                if size.width == 0.0 || size.height == 0.0 {
                    continue;
                }
                let is_new = self.unmeasured.borrow_mut().remove(&*id);
                let is_other = node.measured.as_ref().map(|measured| measured.size) != Some(size);
                if is_new || is_other {
                    let handles = handles_of(element, zoom);
                    let measured = Shared::new(MeasuredCard { size, handles });
                    found.push((Rc::clone(&node.id), measured, is_other));
                }
            }
        }
        if found.is_empty() {
            return;
        }
        let heights: Vec<(Rc<str>, f64)> = found
            .iter()
            .filter(|(_, _, is_other)| *is_other)
            .map(|(id, measured, _)| (Rc::clone(id), measured.size.height))
            .collect();
        {
            let mut nodes = self.nodes;
            let mut nodes = nodes.write();
            for (id, measured, _) in found {
                if let Some(node) = nodes.iter_mut().find(|node| node.id == id) {
                    node.measured = Some(measured);
                }
            }
        }
        if self.is_fit_waiting.take() {
            self.fit_view(0.0);
        }
        if let Some(events) = self.events.get().filter(|_| !heights.is_empty()) {
            events.on_measured.call(heights);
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
        let root = self.renderer.get();
        let Some(root) = root.as_ref().and_then(|root| root.dyn_ref::<HtmlElement>()) else {
            return;
        };
        // Nothing around it is shown.
        if root.get_client_rects().length() == 0 {
            return;
        }
        let length = |length: i32| {
            if length == 0 {
                FALLBACK_LENGTH
            } else {
                f64::from(length)
            }
        };
        self.size.set(Size {
            width: length(root.offset_width()),
            height: length(root.offset_height()),
        });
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
        self.grip_again();
    }

    pub(super) fn draw_at(&self, viewport: Viewport) {
        self.viewport.set(viewport);
        if let Some(layer) = self.layer.get() {
            set(&layer, "style", &layer_style(viewport));
        }
        if let Some(background) = self.background.get() {
            let dots = Dots::at(viewport);
            set(&background, "x", &dots.x);
            set(&background, "y", &dots.y);
            set(&background, "width", &dots.gap);
            set(&background, "height", &dots.gap);
            set(&background, "patternTransform", &dots.transform);
            if let Some(dot) = background.first_element_child() {
                for name in ["cx", "cy", "r"] {
                    set(&dot, name, &dots.radius);
                }
            }
        }
        if self.connection.peek().is_some() {
            let mut moved = self.moved_under_link;
            moved += 1;
        }
    }

    pub(super) fn stop_gliding(&self) {
        let gliding = self.gliding.take();
        drop(gliding);
    }

    /// Moves the canvas until every card shows. Nothing happens before the cards were measured.
    pub fn fit_view(&self, duration_ms: f64) {
        if duration_ms <= 0.0 {
            self.fit(0.0);
            return;
        }
        // The library waits for a frame when no card changed, so the way starts there.
        let this = self.clone();
        let frame = Frame::new(move || {
            let ran = this.gliding.take();
            this.fit(duration_ms);
            drop(ran);
        });
        self.stop_gliding();
        self.gliding.replace(frame);
    }

    /// Shows all cards at once, or when the next card was measured while one has no size yet.
    pub fn fit_when_measured(&self) {
        let is_measured = |node: &FlowNode| node.hidden || node.measured.is_some();
        let are_measured = self.nodes.peek().iter().all(is_measured);
        self.is_fit_waiting.set(!are_measured);
        if are_measured {
            self.fit_view(0.0);
        }
    }

    fn fit(&self, duration_ms: f64) {
        let bounds = {
            let nodes = self.nodes.peek();
            let shown = nodes
                .iter()
                .filter(|node| !node.hidden && node.measured.is_some());
            bounds_of(shown.map(FlowNode::rect))
        };
        let Some(bounds) = bounds else {
            return;
        };
        let size = self.size.get();
        let to = viewport_for_bounds(
            bounds,
            size,
            MIN_ZOOM,
            FIT_MAX_ZOOM.min(MAX_ZOOM),
            FIT_PADDING_PERCENT,
        );
        self.stop_gliding();
        if duration_ms > 0.0 {
            let glide = Glide::new(self.viewport.get(), to, size);
            self.glide(glide, page::now(), duration_ms);
        } else {
            self.show(to);
        }
    }

    fn glide(&self, glide: Glide, started_at: f64, duration_ms: f64) {
        let this = self.clone();
        let frame = Frame::new(move || {
            let ran = this.gliding.take();
            let time = ((page::now() - started_at) / duration_ms).min(1.0);
            this.show(glide.at(ease_in_out(time)));
            if time < 1.0 {
                this.glide(glide, started_at, duration_ms);
            }
            drop(ran);
        });
        self.gliding.replace(frame);
    }

    /// Moves the canvas until a card is in its middle, when nothing of the card shows.
    pub(super) fn bring_into_view(&self, id: &str) {
        let Some(node) = self.peek_node(id).filter(|node| node.measured.is_some()) else {
            return;
        };
        let (rect, viewport, size) = (node.rect(), self.viewport.get(), self.size.get());
        if is_in_view(rect, viewport, size) {
            return;
        }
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

fn set(element: &WebElement, name: &str, value: &str) {
    // Fails only for a name that is none.
    let _ = element.set_attribute(name, value);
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

/// Whether two cards show the same, so that the older one can stay.
///
/// The original draws every card again when the workflow was read again. Here one with the same task in it stays.
/// Without a new read, the original does not look at the name of the project, which is a text for a project that is
/// gone: it stays in the old language after a language change. Kept.
#[must_use]
pub fn is_same_data(one: &WorkflowNodeData, other: &WorkflowNodeData) -> bool {
    let no_end = |ends: &WorkflowBoardEnds| ends.todo.is_none() && ends.done.is_none();
    let same_ends = match (&one.ends, &other.ends) {
        (Some(one), Some(other)) => one == other,
        (Some(ends), None) | (None, Some(ends)) => no_end(ends),
        (None, None) => true,
    };
    let is_same_read = one.view_task == other.view_task;
    (is_same_read || (*one.view_task == *other.view_task && one.project_name == other.project_name))
        && one.can_wait == other.can_wait
        && one.can_block == other.can_block
        && one.editable == other.editable
        && one.done_color == other.done_color
        && one.waiting == other.waiting
        && same_ends
}

/// The cards after the workflow was read again. One that did not change stays the same card, and each keeps what
/// it measured.
#[must_use]
pub fn reseeded(current: &[FlowNode], derived: &[FlowNode]) -> Vec<FlowNode> {
    let next = derived.iter().map(|node| {
        let Some(before) = current.iter().find(|before| before.id == node.id) else {
            return node.clone();
        };
        let data = if is_same_data(&before.data, &node.data) {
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
