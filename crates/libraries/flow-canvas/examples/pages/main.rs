//! Three cards with two lines, to pan, zoom, move and link by hand. The canvas knows nothing of what they show.
//!
//! The page writes down what the canvas tells it in `data-told`, and has hidden buttons that a test presses by script,
//! so that it can change something while the mouse is held. `examples/original/main.tsx` is the library with the same.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_flow_canvas::geometry::{HandleType, Point, Side, bezier_path};
use kangentic_flow_canvas::state::reseeded;
use kangentic_flow_canvas::{
    ConnectionLineView, EdgeView, Flow, FlowCanvas, FlowEdge, FlowEvents, FlowNode, FlowParts,
    Handle, NodeView,
};
use kangentic_page::faults::{Faults, provide_faults};
use kangentic_page::page;
use kangentic_page_counters as _;
use serde_json::json;

const STYLES: &str = "
html, body, #main, #stage { height: 100%; margin: 0; font: 14px sans-serif; }
#stage.small { width: 420px; height: 300px; }
#stage.flat { width: 0; height: 0; }
#stage.gone { display: none; }
.card { position: relative; padding: 16px 24px; border: 1px solid gray; border-radius: 6px; background: Canvas; }
.selected .card { border-color: royalblue; }
.react-flow__handle.whole { inset: 0; width: 100%; height: 100%; border: none; border-radius: 0; opacity: 0; transform: none; pointer-events: none !important; }
[data-linking] .react-flow__handle.whole { pointer-events: all !important; }
path { fill: none; stroke: gray; stroke-width: 2; }
";

const CONTROLS: [&str; 21] = [
    "many",
    "others",
    "none",
    "choose",
    "fix",
    "loosen",
    "hide",
    "show",
    "remove",
    "reread",
    "dots",
    "connectable",
    "away",
    "small",
    "flat",
    "gone",
    "whole",
    "fit",
    "glide",
    "blink",
    "tell",
];

type Card = FlowNode<Rc<str>>;
type Lines = Rc<Vec<Rc<FlowEdge<()>>>>;

fn main() {
    dioxus::launch(Page);
}

fn told(words: &str) {
    let root = page::document().and_then(|document| document.document_element());
    if let Some(root) = root {
        let before = root.get_attribute("data-told").unwrap_or_default();
        // Fails only for a name that is none.
        let _ = root.set_attribute("data-told", &format!("{before}{words}\n"));
    }
}

#[component]
fn TextCard(flow: Flow<Rc<str>>, id: Rc<str>, text: Rc<str>) -> Element {
    let is_connectable = &*text != "Closed";
    rsx! {
        div { class: "card",
            Handle {
                flow: flow.clone(),
                node_id: Rc::clone(&id),
                handle_type: HandleType::Target,
                position: Side::Left,
                is_connectable,
                class: "way-in",
                top: 20.0,
            }
            {&*text}
            if &*text == "Fields" {
                input {}
                button { r#type: "button", class: "inner", "press" }
                span { class: "nokey", tabindex: "0", "nokey" }
                span { class: "nowheel", "nowheel" }
                span { class: "nodrag", "nodrag" }
                span { class: "nodrag nopan", "nopan" }
            }
            Handle {
                flow: flow.clone(),
                node_id: Rc::clone(&id),
                handle_type: HandleType::Source,
                position: Side::Right,
                is_connectable,
                class: "way-out",
                top: 20.0,
            }
            Handle {
                flow,
                node_id: id,
                id: "card",
                handle_type: HandleType::Target,
                position: Side::Left,
                is_connectable,
                class: "whole",
            }
        }
    }
}

fn card_of(view: NodeView<Rc<str>>) -> Element {
    rsx! {
        TextCard { flow: view.flow, id: view.id, text: view.data }
    }
}

fn line(view: EdgeView<()>) -> Element {
    rsx! {
        path { d: bezier_path(view.start, Side::Right, view.end, Side::Left) }
    }
}

fn connection_line(view: ConnectionLineView) -> Element {
    rsx! {
        path { d: bezier_path(view.start, view.start_side, view.end, view.end_side) }
        if let Some(card) = view.card {
            circle { cx: "{card.x}", cy: "{card.y}", r: "3" }
        }
    }
}

const PARTS: FlowParts<Rc<str>, ()> = FlowParts {
    node_type: "text",
    node: card_of,
    edge_type: "plain",
    edge: line,
    connection_line,
    dots_color: "gray",
    node_description: || "Use the arrow keys to move the selected card.".to_owned(),
    moved_text: |direction, x, y| format!("Moved {direction} to {x}, {y}."),
};

fn card(id: &str, text: &str, x: f64, y: f64) -> Card {
    FlowNode {
        id: Rc::from(id),
        position: Point { x, y },
        selected: false,
        hidden: false,
        draggable: true,
        data: Rc::from(text),
        measured: None,
        dragging: false,
    }
}

fn three() -> Vec<Card> {
    vec![
        card("one", "First", 0.0, 0.0),
        card("two", "Second", 220.0, 80.0),
        card("three", "Third", 440.0, 0.0),
    ]
}

fn hundred() -> Vec<Card> {
    let places = (0..100).map(|at| (at, f64::from(at % 10) * 200.0, f64::from(at / 10) * 100.0));
    places
        .map(|(at, x, y)| card(&format!("n{at}"), &format!("Card {at}"), x, y))
        .collect()
}

fn others() -> Vec<Card> {
    vec![
        card("fields", "Fields", 0.0, 0.0),
        card("closed", "Closed", 0.0, 120.0),
        card(
            "\u{65e5}\u{672c} \u{5d0}",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{1f600}",
            300.0,
            120.0,
        ),
    ]
}

fn line_between(source: &str, target: &str) -> FlowEdge<()> {
    FlowEdge {
        id: format!("{source}-{target}"),
        label: None,
        source: Rc::from(source),
        target: Rc::from(target),
        hidden: false,
        class: None,
        data: (),
    }
}

fn first_lines() -> Lines {
    let named = FlowEdge {
        label: Some("Second waits for First".to_owned()),
        class: Some("own"),
        ..line_between("one", "two")
    };
    Rc::new(vec![Rc::new(named), Rc::new(line_between("two", "three"))])
}

/// What the canvas says of the link that is being drawn.
#[component]
fn Link(flow: Flow<Rc<str>>) -> Element {
    let Some(connection) = flow.connection() else {
        return VNode::empty();
    };
    let to = connection.to.as_ref();
    let said = json!([
        &*connection.from.key,
        connection.from.id,
        connection.from_point.x,
        connection.from_point.y,
        connection.from_side,
        connection.pointer.x,
        connection.pointer.y,
        connection.to_point.x,
        connection.to_point.y,
        connection.to_side,
        to.map(|to| &*to.key),
        to.map(|to| &to.id),
        to.map(|to| to.handle_type),
        connection.is_valid,
    ]);
    rsx! {
        i { id: "link", "data-link": "{said}" }
    }
}

#[component]
fn Page() -> Element {
    // A test fails on an error it did not expect, so no canvas can tell a fault unseen. The canvas takes them when
    // it is made, so this comes first.
    provide_faults(Faults::new(|part, fault| {
        web_sys::console::error_1(&format!("fault {part} {fault}").into());
    }));
    let flow = use_hook(|| {
        let flow = Flow::new(three(), 4.0);
        flow.fit_when_measured();
        flow
    });
    let mut edges = use_signal(first_lines);
    let mut has_dots = use_signal(|| true);
    let mut is_connectable = use_signal(|| true);
    let mut is_shown = use_signal(|| true);
    let mut stage = use_signal(|| "");
    let change = {
        let flow = flow.clone();
        move |id: Option<&str>, does: &dyn Fn(&mut Card)| {
            flow.change_nodes(|nodes| {
                let mut nodes = nodes.to_vec();
                for node in &mut nodes {
                    if id.is_none_or(|id| *node.id == *id) {
                        does(node);
                    }
                }
                nodes
            });
        }
    };
    let choose = use_callback({
        let change = change.clone();
        move |id: Option<Rc<str>>| {
            change(None, &|node| node.selected = id.as_ref() == Some(&node.id))
        }
    });
    flow.hear(FlowEvents {
        on_node_click: use_callback(move |id| {
            told(&format!("click {id}"));
            choose.call(Some(id));
        }),
        on_node_double_click: use_callback(|id| told(&format!("double {id}"))),
        on_node_context_menu: use_callback(|(id, Point { x, y })| {
            told(&format!("menu {id} {x} {y}"));
        }),
        on_pane_click: use_callback(move |()| {
            told("pane");
            choose.call(None);
        }),
        on_drag_start: use_callback(|()| told("start")),
        on_drag_stop: use_callback(|(id, Point { x, y })| told(&format!("stop {id} {x} {y}"))),
        on_connect: use_callback(move |(from, to): (Rc<str>, Rc<str>)| {
            told(&format!("connect {from} {to}"));
            let mut next = edges.peek().to_vec();
            next.push(Rc::new(line_between(&from, &to)));
            edges.set(Rc::new(next));
        }),
        is_valid_connection: use_callback(move |(from, to): (Rc<str>, Rc<str>)| {
            let is_there = |edge: &Rc<FlowEdge<()>>| edge.source == from && edge.target == to;
            from != to && !edges.peek().iter().any(is_there)
        }),
        on_measured: use_callback(|heights: Vec<(Rc<str>, f64)>| {
            let heights = heights.iter().map(|(id, height)| format!(" {id}={height}"));
            told(&format!("measured{}", heights.collect::<String>()));
        }),
    });
    let mut hide_lines = move |is_hidden: bool| {
        let lines = edges.peek().to_vec().into_iter();
        let lines = lines.map(|edge| {
            Rc::new(FlowEdge {
                hidden: is_hidden && &*edge.source == "one",
                ..(*edge).clone()
            })
        });
        let lines = lines.collect();
        edges.set(Rc::new(lines));
    };
    let control = {
        let flow = flow.clone();
        move |name: &str| match name {
            "many" => {
                flow.change_nodes(|_| hundred());
                let lines = (1..100)
                    .map(|at| line_between(&format!("n{}", at - 1), &format!("n{at}")))
                    .map(Rc::new);
                edges.set(Rc::new(lines.collect()));
            }
            "others" => {
                flow.change_nodes(|_| others());
                edges.set(Rc::default());
            }
            "none" => {
                flow.change_nodes(|_| Vec::new());
                edges.set(Rc::default());
            }
            "choose" => choose.call(Some(Rc::from("one"))),
            "fix" => change(Some("one"), &|node| node.draggable = false),
            "loosen" => change(Some("one"), &|node| node.draggable = true),
            "hide" => {
                change(Some("one"), &|node| node.hidden = true);
                hide_lines(true);
            }
            "show" => {
                change(Some("one"), &|node| node.hidden = false);
                hide_lines(false);
            }
            "remove" => flow.change_nodes(|nodes| {
                let nodes = nodes.iter().filter(|node| &*node.id != "one");
                nodes.cloned().collect()
            }),
            // The cards are read again: one has another text, one another place, and each keeps what it measured.
            "reread" => {
                let read = [
                    card("one", "First", 0.0, 0.0),
                    card("two", "Second and longer\u{2026}", 220.0, 80.0),
                    card("three", "Third", 440.0, 60.0),
                ];
                flow.change_nodes(|nodes| reseeded(nodes, &read, |before, now| before == now));
            }
            "dots" => has_dots.toggle(),
            "connectable" => is_connectable.toggle(),
            "away" => {
                is_shown.toggle();
                // Who shows a canvas asks for this each time, as at the start.
                if *is_shown.peek() {
                    flow.fit_when_measured();
                }
            }
            "whole" => stage.set(""),
            "small" => stage.set("small"),
            "flat" => stage.set("flat"),
            "gone" => stage.set("gone"),
            "fit" => flow.fit_view(0.0),
            "glide" => flow.fit_view(300.0),
            "blink" => flow.fit_view(10.0),
            _ => {
                for node in flow.peek_nodes() {
                    if let Some(Point { x, y }) = flow.position_of(&node.id) {
                        told(&format!("node {} {x} {y}", node.id));
                    }
                }
            }
        }
    };
    let ready = flow.is_initialized();
    let from = flow.linking_from();
    rsx! {
        style { {STYLES} }
        div { id: "controls", style: "display: none;",
            for name in CONTROLS {
                button {
                    key: "{name}",
                    r#type: "button",
                    id: name,
                    onclick: {
                        let mut control = control.clone();
                        move |_| control(name)
                    },
                }
            }
        }
        div {
            id: "stage",
            class: stage(),
            "data-linking": from.as_deref(),
            "data-ready": "{ready}",
            if is_shown() {
                FlowCanvas {
                    flow: flow.clone(),
                    edges: edges(),
                    parts: PARTS,
                    has_dots: has_dots(),
                    nodes_connectable: is_connectable(),
                }
            }
            Link { flow }
        }
    }
}
