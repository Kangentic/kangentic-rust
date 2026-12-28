//! Draws the canvas, in the library's markup.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::Number;
use kangentic_ui_common::page::{self, ElementRef, Listener, SizeWatch, WebEvent};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use super::geometry::{HandleType, Side, Viewport};
use super::gestures::{client_point, is_field, is_port, listen, port_id};
use super::state::{Dots, Flow, FlowEdge, FlowNode, PortName, layer_style};
use super::styles::add_styles;
use crate::workflow_aria_labels::node_description;
use crate::workflow_edge::{WorkflowConnectionLine, WorkflowEdge};
use crate::workflow_layout::Point;
use crate::workflow_task_node::WorkflowTaskNode;

/// What is selected lies over the rest.
const SELECTED_Z: u32 = 1000;

/// The library takes the browser's own answer to a finger away, where it listens to fingers.
const NO_TAP_HIGHLIGHT: &str = " -webkit-tap-highlight-color: rgba(0, 0, 0, 0);";
const NO_TOUCH_ACTION: &str = " touch-action: none;";

const CONTAINER_STYLE: &str = "position: absolute; width: 100%; height: 100%; top: 0px; left: 0px;";

/// The canvas with its cards and lines. `children` are drawn over it.
#[component]
pub fn FlowCanvas(
    flow: Flow,
    edges: Rc<Vec<Rc<FlowEdge>>>,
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
                        Edges { flow: flow.clone(), edges }
                        if nodes_connectable {
                            ConnectionLine { flow: flow.clone() }
                        }
                        div { class: "react-flow__edgelabel-renderer" }
                        Nodes { flow: flow.clone() }
                        div { class: "react-flow__viewport-portal" }
                    }
                }
            }
            if has_dots {
                Background { flow: flow.clone() }
            }
            {children}
            div { id: "react-flow__node-desc-1", style: "display: none;", {node_description(false)} }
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
fn Pane(flow: Flow, children: Element) -> Element {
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
fn Background(flow: Flow) -> Element {
    // Where it is now is written past the drawing, so this never says another place.
    let dots = use_hook(|| Rc::new(Dots::at(Viewport::default())));
    rsx! {
        svg {
            class: "react-flow__background",
            style: "position: absolute; width: 100%; height: 100%; top: 0px; left: 0px; --xy-background-pattern-color-props: var(--color-edge-input);",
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
fn Announcement(flow: Flow) -> Element {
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
fn Nodes(flow: Flow) -> Element {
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
                }
            }
        }
    }
}

fn node_class(node: &FlowNode) -> String {
    let parts = [
        (true, "react-flow__node react-flow__node-workflowTask"),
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
fn Node(flow: Flow, sizes: CardSizes, node: FlowNode) -> Element {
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
            } else if flow.step_card(&id, &key, event.modifiers().shift()) {
                event.prevent_default();
            }
        }
    };
    rsx! {
        div {
            class: node_class(&node),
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
            WorkflowTaskNode {
                flow: flow.clone(),
                id: Rc::clone(&id),
                data: node.data.clone(),
                selected: node.selected,
            }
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
fn Edges(flow: Flow, edges: Rc<Vec<Rc<FlowEdge>>>) -> Element {
    let nodes = flow.nodes.read();
    let by_id: HashMap<&str, &FlowNode> = nodes.iter().map(|node| (&*node.id, node)).collect();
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
                }
            }
        }
    }
}

#[component]
fn Edge(edge: Rc<FlowEdge>, start: Point, end: Point, is_raised: bool) -> Element {
    let layer = if is_raised { SELECTED_Z } else { 0 };
    let class = if edge.is_arranging {
        "react-flow__edge react-flow__edge-workflowLink workflow-edge-arranging nopan inactive"
    } else {
        "react-flow__edge react-flow__edge-workflowLink nopan inactive"
    };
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
                WorkflowEdge { edge: Rc::clone(&edge), start, end }
            }
        }
    }
}

#[component]
fn ConnectionLine(flow: Flow) -> Element {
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
                WorkflowConnectionLine {
                    start: connection.from_point,
                    start_side: connection.from_side,
                    end: flow.viewport().to_canvas(connection.to_point),
                    end_side: connection.to_side,
                    card: valid_end.and_then(|to| flow.position_of(&to.key)),
                }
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
pub fn Handle(
    flow: Flow,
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
