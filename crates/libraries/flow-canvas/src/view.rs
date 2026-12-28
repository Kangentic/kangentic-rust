//! Draws the canvas, in the library's markup.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::fn_addr_eq;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_page::page::{self, ElementRef, Listener, SizeWatch, WebEvent};
use kangentic_shared_types::Number;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use super::geometry::{HandleType, Point, Side, Viewport};
use super::gestures::{client_point, is_field, is_port, listen, port_id};
use super::state::{Dots, Flow, FlowEdge, FlowNode, PortName, layer_style};
use super::styles::add_styles;

/// What is selected lies over the rest.
const SELECTED_Z: u32 = 1000;

/// The library takes the browser's own answer to a finger away, where it listens to fingers.
const NO_TAP_HIGHLIGHT: &str = " -webkit-tap-highlight-color: rgba(0, 0, 0, 0);";
const NO_TOUCH_ACTION: &str = " touch-action: none;";

const CONTAINER_STYLE: &str = "position: absolute; width: 100%; height: 100%; top: 0px; left: 0px;";

/// A card, for what draws it.
pub struct NodeView<Data: 'static> {
    pub flow: Flow<Data>,
    pub id: Rc<str>,
    pub data: Data,
    pub selected: bool,
}

/// A line and its two ends on the canvas, for what draws it.
pub struct EdgeView<Data> {
    pub edge: Rc<FlowEdge<Data>>,
    pub start: Point,
    pub end: Point,
}

/// The line of a link that is being drawn, for what draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConnectionLineView {
    pub start: Point,
    pub start_side: Side,
    pub end: Point,
    pub end_side: Side,
    /// The corner of the card it may end at.
    pub card: Option<Point>,
}

/// What the canvas draws with. The library takes these as `nodeTypes`, `edgeTypes`, `connectionLineComponent`,
/// `ariaLabelConfig` and the `color` of its background.
///
/// Each function that draws should do no more than name a component. A component is drawn again only when what it is
/// given changes, and the function runs at every move of its card.
pub struct FlowParts<Data: 'static, EdgeData: 'static> {
    /// Ends the class of a card, after `react-flow__node-`.
    pub node_type: &'static str,
    pub node: fn(NodeView<Data>) -> Element,
    /// Ends the class of a line, after `react-flow__edge-`.
    pub edge_type: &'static str,
    pub edge: fn(EdgeView<EdgeData>) -> Element,
    pub connection_line: fn(ConnectionLineView) -> Element,
    pub dots_color: &'static str,
    /// What a screen reader says of every card.
    pub node_description: fn() -> String,
    /// What it says when an arrow key moved a card `left`, `right`, `up` or `down`, with its new place.
    pub moved_text: fn(&str, f64, f64) -> String,
}

impl<Data, EdgeData> Clone for FlowParts<Data, EdgeData> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Data, EdgeData> Copy for FlowParts<Data, EdgeData> {}

impl<Data, EdgeData> PartialEq for FlowParts<Data, EdgeData> {
    fn eq(&self, other: &Self) -> bool {
        self.node_type == other.node_type
            && self.edge_type == other.edge_type
            && self.dots_color == other.dots_color
            && fn_addr_eq(self.node, other.node)
            && fn_addr_eq(self.edge, other.edge)
            && fn_addr_eq(self.connection_line, other.connection_line)
            && fn_addr_eq(self.node_description, other.node_description)
            && fn_addr_eq(self.moved_text, other.moved_text)
    }
}

/// The canvas with its cards and lines. `children` are drawn over it.
#[component]
pub fn FlowCanvas<Data: Clone + PartialEq + 'static, EdgeData: Clone + PartialEq + 'static>(
    flow: Flow<Data>,
    edges: Rc<Vec<Rc<FlowEdge<EdgeData>>>>,
    parts: FlowParts<Data, EdgeData>,
    /// Whether the dots of a canvas one can change show.
    has_dots: bool,
    nodes_connectable: bool,
    children: Element,
) -> Element {
    use_hook(add_styles);
    let held = use_hook(|| Rc::new(RefCell::new(Vec::<Listener>::new())));
    let own_size = use_hook(|| {
        let flow = flow.clone();
        Rc::new(SizeWatch::new(move || flow.take_size()))
    });
    use_drop({
        let (flow, held) = (flow.clone(), Rc::clone(&held));
        move || {
            drop(held.take());
            flow.end();
        }
    });
    let tap_highlight = if flow.has_touch_screen {
        NO_TAP_HIGHLIGHT
    } else {
        ""
    };
    rsx! {
        div {
            "data-testid": "rf__wrapper",
            class: "react-flow",
            role: "application",
            style: "width: 100%; height: 100%; overflow: hidden; position: relative; z-index: 0;",
            onmounted: {
                let flow = flow.clone();
                move |event: MountedEvent| flow.root.keep(&event)
            },
            // A card that gets the focus outside the canvas must not scroll it.
            onscroll: {
                let flow = flow.clone();
                move |_| {
                    if let Some(root) = flow.root.get() {
                        root.set_scroll_top(0);
                        root.set_scroll_left(0);
                    }
                }
            },
            div {
                class: "react-flow__renderer",
                style: "{CONTAINER_STYLE}{tap_highlight}",
                onmounted: {
                    let (flow, held) = (flow.clone(), Rc::clone(&held));
                    move |event: MountedEvent| {
                        flow.renderer.keep(&event);
                        flow.take_size();
                        let Some(renderer) = flow.renderer.get() else {
                            return;
                        };
                        held.replace(listen(&flow, &renderer));
                        if let Some(watch) = &*own_size {
                            watch.watch(&renderer);
                        }
                    }
                },
                Pane { flow: flow.clone(),
                    div {
                        class: "react-flow__viewport xyflow__viewport react-flow__container",
                        style: layer_style(Viewport::default()),
                        onmounted: {
                            let flow = flow.clone();
                            move |event: MountedEvent| {
                                flow.layer.keep(&event);
                                flow.show_again();
                            }
                        },
                        Edges { flow: flow.clone(), edges, parts }
                        if nodes_connectable {
                            ConnectionLine { flow: flow.clone(), parts }
                        }
                        div { class: "react-flow__edgelabel-renderer" }
                        Nodes { flow: flow.clone(), parts }
                        div { class: "react-flow__viewport-portal" }
                    }
                }
            }
            if has_dots {
                Background { flow: flow.clone(), color: parts.dots_color }
            }
            {children}
            div { id: "react-flow__node-desc-1", style: "display: none;", {(parts.node_description)()} }
            // The original leaves this one as the library has it, in English in every language. Kept.
            div { id: "react-flow__edge-desc-1", style: "display: none;",
                "Press enter or space to select an edge. You can then press delete to remove it or escape to cancel."
            }
            Announcement { flow: flow.clone() }
        }
    }
}

/// Whether the event is about the pane itself and nothing on it.
fn is_on(pane: &ElementRef, event: Option<web_sys::Event>) -> bool {
    let target = event.as_ref().and_then(page::target_node);
    let pane = pane.get().map(web_sys::Node::from);
    target.is_some() && target == pane
}

#[component]
fn Pane<Data: Clone + PartialEq + 'static>(flow: Flow<Data>, children: Element) -> Element {
    let pane = page::use_element_ref();
    let class = if (flow.is_panning)() {
        "react-flow__pane draggable dragging"
    } else {
        "react-flow__pane draggable"
    };
    rsx! {
        div {
            class,
            style: CONTAINER_STYLE,
            onmounted: {
                let pane = pane.clone();
                move |event: MountedEvent| pane.keep(&event)
            },
            onpointerup: {
                let (flow, pane) = (flow.clone(), pane.clone());
                move |event: PointerEvent| {
                    if is_on(&pane, event.web()) && flow.connection.peek().is_some() {
                        flow.link_ended_on_pane.set(true);
                    }
                }
            },
            onclick: move |event: MouseEvent| {
                if !is_on(&pane, event.web()) {
                    return;
                }
                if flow.link_ended_on_pane.take() || flow.connection.peek().is_some() {
                    return;
                }
                if let Some(events) = flow.events.get() {
                    events.on_pane_click.call(());
                }
            },
            {children}
        }
    }
}

#[component]
fn Background<Data: Clone + PartialEq + 'static>(flow: Flow<Data>, color: &'static str) -> Element {
    // Where it is now is written past the drawing, so this never says another place.
    let dots = use_hook(|| Rc::new(Dots::at(Viewport::default())));
    rsx! {
        svg {
            class: "react-flow__background",
            style: "position: absolute; width: 100%; height: 100%; top: 0px; left: 0px; --xy-background-pattern-color-props: {color};",
            "data-testid": "rf__background",
            pattern {
                id: "pattern-1",
                x: dots.x.clone(),
                y: dots.y.clone(),
                width: dots.gap.clone(),
                height: dots.gap.clone(),
                pattern_units: "userSpaceOnUse",
                pattern_transform: dots.transform.clone(),
                onmounted: move |event: MountedEvent| {
                    flow.background.keep(&event);
                    flow.show_again();
                },
                circle {
                    cx: dots.radius.clone(),
                    cy: dots.radius.clone(),
                    r: dots.radius.clone(),
                    class: "react-flow__background-pattern dots",
                }
            }
            rect {
                x: "0",
                y: "0",
                width: "100%",
                height: "100%",
                fill: "url(#pattern-1)",
            }
        }
    }
}

#[component]
fn Announcement<Data: Clone + PartialEq + 'static>(flow: Flow<Data>) -> Element {
    rsx! {
        div {
            id: "react-flow__aria-live-1",
            "aria-live": "assertive",
            "aria-atomic": "true",
            style: "position: absolute; width: 1px; height: 1px; margin: -1px; border: 0px; padding: 0px; overflow: hidden; clip: rect(0px, 0px, 0px, 0px); clip-path: inset(100%);",
            {(flow.announcement)()}
        }
    }
}

/// Watches the size of every card with one watcher.
#[derive(Clone)]
struct CardSizes(Rc<Option<SizeWatch>>);

impl PartialEq for CardSizes {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Nodes<Data: Clone + PartialEq + 'static, EdgeData: Clone + PartialEq + 'static>(
    flow: Flow<Data>,
    parts: FlowParts<Data, EdgeData>,
) -> Element {
    let sizes = use_hook(|| {
        let flow = flow.clone();
        CardSizes(Rc::new(SizeWatch::of_each(move |resized| {
            let elements: Vec<WebElement> =
                resized.into_iter().map(|resized| resized.element).collect();
            flow.measure(&elements);
        })))
    });
    let nodes = flow.nodes.read();
    rsx! {
        div { class: "react-flow__nodes", style: CONTAINER_STYLE,
            for node in nodes.iter() {
                Node {
                    key: "{node.id}",
                    flow: flow.clone(),
                    sizes: sizes.clone(),
                    node: node.clone(),
                    parts,
                }
            }
        }
    }
}

fn node_class<Data>(node: &FlowNode<Data>, node_type: &str) -> String {
    let kind = format!("react-flow__node react-flow__node-{node_type}");
    let parts = [
        (true, kind.as_str()),
        (node.draggable, "nopan"),
        (node.selected, "selected"),
        (true, "selectable"),
        (node.draggable, "draggable"),
        (node.dragging, "dragging"),
    ];
    joined(&parts)
}

/// `classcat`
fn joined(parts: &[(bool, &str)]) -> String {
    let parts = parts.iter().filter(|(has, _)| *has);
    parts.map(|(_, part)| *part).collect::<Vec<_>>().join(" ")
}

#[component]
fn Node<Data: Clone + PartialEq + 'static, EdgeData: Clone + PartialEq + 'static>(
    flow: Flow<Data>,
    sizes: CardSizes,
    node: FlowNode<Data>,
    parts: FlowParts<Data, EdgeData>,
) -> Element {
    let element = page::use_element_ref();
    // The library leaves these styles on a card that can no longer be dragged. Kept.
    let was_draggable = use_hook(|| Rc::new(Cell::new(false)));
    was_draggable.set(!node.hidden && (node.draggable || was_draggable.get()));
    if node.hidden {
        return VNode::empty();
    }
    let id = Rc::clone(&node.id);
    let [x, y] = [node.position.x, node.position.y].map(Number::new);
    let layer = if node.selected { SELECTED_Z } else { 0 };
    let visibility = if node.measured.is_some() {
        "visible"
    } else {
        "hidden"
    };
    let touch_styles = if flow.has_touch_screen && was_draggable.get() {
        [NO_TOUCH_ACTION, NO_TAP_HIGHLIGHT].concat()
    } else {
        String::new()
    };
    let onkeydown = {
        let (flow, id, element) = (flow.clone(), Rc::clone(&id), element.clone());
        move |event: KeyboardEvent| {
            let web = event.web();
            let target = web.as_ref().and_then(page::target_node);
            let target = target.and_then(|target| target.dyn_into::<WebElement>().ok());
            if target.is_some_and(|target| is_field(&target)) {
                return;
            }
            let key = event.key().to_string();
            if key == "Escape" {
                if flow.peek_node(&id).is_some_and(|node| node.selected) {
                    let element = element.clone();
                    page::next_frame(move || blur(&element));
                }
            } else if flow.step_card(&id, &key, event.modifiers().shift(), parts.moved_text) {
                event.prevent_default();
            }
        }
    };
    rsx! {
        div {
            class: node_class(&node, parts.node_type),
            style: "z-index: {layer}; transform: translate({x}px, {y}px); pointer-events: all; visibility: {visibility};{touch_styles}",
            "data-id": "{id}",
            "data-testid": "rf__node-{id}",
            tabindex: "0",
            role: "group",
            "aria-roledescription": "node",
            "aria-describedby": "react-flow__node-desc-1",
            onmounted: {
                let (flow, id, element) = (flow.clone(), Rc::clone(&id), element.clone());
                move |event: MountedEvent| {
                    element.keep(&event);
                    flow.unmeasured.borrow_mut().insert(Rc::clone(&id));
                    if let (Some(card), Some(sizes)) = (element.get(), &*sizes.0) {
                        sizes.watch(&card);
                    }
                }
            },
            onclick: {
                let (flow, id) = (flow.clone(), Rc::clone(&id));
                move |_| {
                    if let Some(events) = flow.events.get() {
                        events.on_node_click.call(Rc::clone(&id));
                    }
                }
            },
            ondoubleclick: {
                let (flow, id) = (flow.clone(), Rc::clone(&id));
                move |_| {
                    if let Some(events) = flow.events.get() {
                        events.on_node_double_click.call(Rc::clone(&id));
                    }
                }
            },
            oncontextmenu: {
                let (flow, id) = (flow.clone(), Rc::clone(&id));
                move |event: MouseEvent| {
                    event.prevent_default();
                    if let Some(events) = flow.events.get() {
                        let place = event.web().map(|event| client_point(&event));
                        let place = place.unwrap_or_default();
                        events.on_node_context_menu.call((Rc::clone(&id), place));
                    }
                }
            },
            onkeydown,
            onfocus: {
                let (flow, id) = (flow.clone(), Rc::clone(&id));
                move |_| {
                    let element = element.get();
                    let is_by_key = element.is_some_and(|element| element.matches(":focus-visible") == Ok(true));
                    if is_by_key {
                        flow.bring_into_view(&id);
                    }
                }
            },
            {(parts.node)(NodeView {
                flow: flow.clone(),
                id: Rc::clone(&id),
                data: node.data.clone(),
                selected: node.selected,
            })}
        }
    }
}

fn blur(element: &ElementRef) {
    let element = element.get();
    if let Some(element) = element.and_then(|element| element.dyn_into::<HtmlElement>().ok()) {
        // Fails only for an element that cannot have the focus.
        let _ = element.blur();
    }
}

#[component]
fn Edges<Data: Clone + PartialEq + 'static, EdgeData: Clone + PartialEq + 'static>(
    flow: Flow<Data>,
    edges: Rc<Vec<Rc<FlowEdge<EdgeData>>>>,
    parts: FlowParts<Data, EdgeData>,
) -> Element {
    let nodes = flow.nodes.read();
    let by_id: HashMap<&str, &FlowNode<Data>> =
        nodes.iter().map(|node| (&*node.id, node)).collect();
    let shown = edges.iter().filter(|edge| !edge.hidden);
    let drawn = shown.filter_map(|edge| {
        let (source, target) = (by_id.get(&*edge.source)?, by_id.get(&*edge.target)?);
        let start = source.handle(HandleType::Source, None)?;
        let end = target.handle(HandleType::Target, None)?;
        let (start, end) = (
            start.line_end(source.position),
            end.line_end(target.position),
        );
        Some((edge, start, end, source.selected || target.selected))
    });
    rsx! {
        div { class: "react-flow__edges",
            for (edge , start , end , is_raised) in drawn {
                Edge {
                    key: "{edge.id}",
                    edge: Rc::clone(edge),
                    start,
                    end,
                    is_raised,
                    parts,
                }
            }
        }
    }
}

#[component]
fn Edge<Data: Clone + PartialEq + 'static, EdgeData: Clone + PartialEq + 'static>(
    edge: Rc<FlowEdge<EdgeData>>,
    start: Point,
    end: Point,
    is_raised: bool,
    parts: FlowParts<Data, EdgeData>,
) -> Element {
    let layer = if is_raised { SELECTED_Z } else { 0 };
    let kind = format!("react-flow__edge react-flow__edge-{}", parts.edge_type);
    let class = joined(&[
        (true, kind.as_str()),
        (edge.class.is_some(), edge.class.unwrap_or_default()),
        (true, "nopan inactive"),
    ]);
    // The original gives a line with no name the library's own, in English. Kept.
    let fallback = || format!("Edge from {} to {}", edge.source, edge.target);
    let label = edge.label.clone().unwrap_or_else(fallback);
    rsx! {
        svg { style: "z-index: {layer};",
            g {
                class,
                role: "img",
                "aria-roledescription": "edge",
                "data-id": edge.id.clone(),
                "data-testid": "rf__edge-{edge.id}",
                "aria-label": label,
                {(parts.edge)(EdgeView { edge: Rc::clone(&edge), start, end })}
            }
        }
    }
}

#[component]
fn ConnectionLine<Data: Clone + PartialEq + 'static, EdgeData: Clone + PartialEq + 'static>(
    flow: Flow<Data>,
    parts: FlowParts<Data, EdgeData>,
) -> Element {
    let size = flow.size.get();
    let Some(connection) = flow.connection().filter(|_| size.width != 0.0) else {
        return VNode::empty();
    };
    // The end is a place on the screen, so the line is another one when the canvas moves.
    let _ = flow.moved_under_link.read();
    let [width, height] = [size.width, size.height].map(Number::new);
    let class = match connection.is_valid {
        Some(true) => "react-flow__connection valid",
        Some(false) => "react-flow__connection invalid",
        None => "react-flow__connection",
    };
    let valid_end = connection
        .to
        .as_ref()
        .filter(|_| connection.is_valid == Some(true));
    rsx! {
        svg {
            width: "{width}",
            height: "{height}",
            class: "react-flow__connectionline react-flow__container",
            g { class,
                {(parts.connection_line)(ConnectionLineView {
                    start: connection.from_point,
                    start_side: connection.from_side,
                    end: flow.viewport().to_canvas(connection.to_point),
                    end_side: connection.to_side,
                    card: valid_end.and_then(|to| flow.position_of(&to.key)),
                })}
            }
        }
    }
}

/// How a port stands to the link that is being drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PortState {
    is_linking: bool,
    is_from: bool,
    is_to: bool,
    is_valid: bool,
}

/// A port of a card. A link starts at a source and ends at a target.
#[component]
pub fn Handle<Data: Clone + PartialEq + 'static>(
    flow: Flow<Data>,
    node_id: Rc<str>,
    id: Option<&'static str>,
    handle_type: HandleType,
    position: Side,
    is_connectable: bool,
    class: &'static str,
    top: Option<f64>,
) -> Element {
    let state = use_memo({
        let node_id = Rc::clone(&node_id);
        move || {
            let connection = flow.connection.read();
            let connection = connection.as_ref();
            let is_this = |port: &PortName| is_port(port, &node_id, id, handle_type);
            let end = connection.and_then(|connection| connection.to.as_ref());
            let is_to = end.is_some_and(is_this);
            PortState {
                is_linking: connection.is_some(),
                is_from: connection.is_some_and(|connection| is_this(&connection.from)),
                is_to,
                is_valid: is_to
                    && connection.is_some_and(|connection| connection.is_valid == Some(true)),
            }
        }
    })();
    let is_target = handle_type == HandleType::Target;
    // A link starts at a source alone, and while one is drawn only a target can be its end.
    let shows_use = is_connectable && is_target == state.is_linking;
    let class = joined(&[
        (true, "react-flow__handle"),
        (true, position.handle_class()),
        (true, "nodrag nopan"),
        (true, class),
        (true, handle_type.as_str()),
        (is_connectable, "connectable"),
        (!is_target, "connectablestart"),
        (true, "connectableend"),
        (state.is_from, "connectingfrom"),
        (state.is_to, "connectingto"),
        (state.is_valid, "valid"),
        (shows_use, "connectionindicator"),
    ]);
    rsx! {
        div {
            "data-handleid": id,
            "data-nodeid": "{node_id}",
            "data-handlepos": position.as_str(),
            "data-id": port_id(&node_id, id, handle_type),
            class,
            style: top.map(|top| format!("top: {}px;", Number::new(top))),
        }
    }
}
