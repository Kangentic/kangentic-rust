//! Three cards with two lines, to pan, zoom, move and link by hand. The canvas knows nothing of what they show.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_flow_canvas::geometry::{HandleType, Point, Side, bezier_path};
use kangentic_flow_canvas::{
    ConnectionLineView, EdgeView, Flow, FlowCanvas, FlowEdge, FlowEvents, FlowNode, FlowParts,
    Handle, NodeView,
};

const STYLES: &str = "
html, body, #main { height: 100%; margin: 0; font: 14px sans-serif; }
.card { padding: 16px 24px; border: 1px solid gray; border-radius: 6px; background: Canvas; }
.selected .card { border-color: royalblue; }
path { fill: none; stroke: gray; stroke-width: 2; }
";

fn main() {
    dioxus::launch(Page);
}

fn card(view: NodeView<&'static str>) -> Element {
    let NodeView { flow, id, data, .. } = view;
    rsx! {
        div { class: "card",
            Handle {
                flow: flow.clone(),
                node_id: Rc::clone(&id),
                handle_type: HandleType::Target,
                position: Side::Left,
                is_connectable: true,
                class: "",
            }
            {data}
            Handle {
                flow,
                node_id: id,
                handle_type: HandleType::Source,
                position: Side::Right,
                is_connectable: true,
                class: "",
            }
        }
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
    }
}

const PARTS: FlowParts<&'static str, ()> = FlowParts {
    node_type: "text",
    node: card,
    edge_type: "plain",
    edge: line,
    connection_line,
    dots_color: "gray",
    node_description: || "Use the arrow keys to move the selected card.".to_owned(),
    moved_text: |direction, x, y| format!("Moved {direction} to {x}, {y}."),
};

fn cards() -> Vec<FlowNode<&'static str>> {
    let cards = [
        ("one", "First", 0.0, 0.0),
        ("two", "Second", 220.0, 80.0),
        ("three", "Third", 440.0, 0.0),
    ];
    let cards = cards.map(|(id, data, x, y)| FlowNode {
        id: Rc::from(id),
        position: Point { x, y },
        selected: false,
        hidden: false,
        draggable: true,
        data,
        measured: None,
        dragging: false,
    });
    cards.into()
}

fn line_between(source: &str, target: &str) -> Rc<FlowEdge<()>> {
    Rc::new(FlowEdge {
        id: format!("{source}-{target}"),
        label: None,
        source: Rc::from(source),
        target: Rc::from(target),
        hidden: false,
        class: None,
        data: (),
    })
}

#[component]
fn Page() -> Element {
    let flow = use_hook(|| {
        let flow = Flow::new(cards(), 4.0);
        flow.fit_when_measured();
        flow
    });
    let mut edges = use_signal(|| {
        Rc::new(vec![
            line_between("one", "two"),
            line_between("two", "three"),
        ])
    });
    let select = use_callback({
        let flow = flow.clone();
        move |id: Option<Rc<str>>| {
            flow.change_nodes(|nodes| {
                let mut nodes = nodes.to_vec();
                for node in &mut nodes {
                    node.selected = id.as_ref() == Some(&node.id);
                }
                nodes
            });
        }
    });
    flow.hear(FlowEvents {
        on_node_click: use_callback(move |id| select.call(Some(id))),
        on_node_double_click: use_callback(|_| ()),
        on_node_context_menu: use_callback(|_| ()),
        on_pane_click: use_callback(move |()| select.call(None)),
        on_drag_start: use_callback(|()| ()),
        on_drag_stop: use_callback(|_| ()),
        on_connect: use_callback(move |(from, to): (Rc<str>, Rc<str>)| {
            let mut next = edges.peek().to_vec();
            next.push(line_between(&from, &to));
            edges.set(Rc::new(next));
        }),
        is_valid_connection: use_callback(move |(from, to): (Rc<str>, Rc<str>)| {
            let is_there = |edge: &Rc<FlowEdge<()>>| edge.source == from && edge.target == to;
            from != to && !edges.peek().iter().any(is_there)
        }),
        on_measured: use_callback(|_| ()),
    });
    rsx! {
        style { {STYLES} }
        FlowCanvas {
            flow,
            edges: edges(),
            parts: PARTS,
            has_dots: true,
            nodes_connectable: true,
        }
    }
}
