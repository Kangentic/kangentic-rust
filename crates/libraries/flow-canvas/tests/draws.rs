//! What a canvas draws again when one of its cards moves, with cards and lines that are no workflow.

#![expect(
    clippy::expect_used,
    reason = "a canvas that was not drawn fails its test"
)]

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_flow_canvas::geometry::{HandleBounds, HandleType, Point, Rect, Side, Size};
use kangentic_flow_canvas::{
    ConnectionLineView, EdgeView, Flow, FlowCanvas, FlowEdge, FlowNode, FlowParts, Measured,
    MeasuredCard, NodeView,
};

thread_local! {
    static FLOW: RefCell<Option<Flow<&'static str>>> = const { RefCell::new(None) };
    static FRAMES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CONTENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[component]
fn Content(id: Rc<str>, data: &'static str, selected: bool) -> Element {
    CONTENTS.with_borrow_mut(|drawn| drawn.push(id.to_string()));
    rsx! {
        p { "data-selected": selected, {data} }
    }
}

fn node(view: NodeView<&'static str>) -> Element {
    FRAMES.with_borrow_mut(|drawn| drawn.push(view.id.to_string()));
    rsx! {
        Content { id: view.id, data: view.data, selected: view.selected }
    }
}

fn edge(view: EdgeView<u8>) -> Element {
    rsx! {
        path { d: "M{view.start.x} L{view.end.x}", "data-weight": "{view.edge.data}" }
    }
}

fn connection_line(_: ConnectionLineView) -> Element {
    VNode::empty()
}

const PARTS: FlowParts<&'static str, u8> = FlowParts {
    node_type: "word",
    node,
    edge_type: "plain",
    edge,
    connection_line,
    dots_color: "red",
    node_description: || "a card".to_owned(),
    moved_text: |direction, _, _| direction.to_owned(),
};

fn card(id: &str, x: f64) -> FlowNode<&'static str> {
    let port = |handle_type, position, x| HandleBounds {
        id: None,
        handle_type,
        position,
        rect: Rect {
            x,
            y: 45.0,
            width: 10.0,
            height: 10.0,
        },
    };
    FlowNode {
        id: Rc::from(id),
        position: Point { x, y: 0.0 },
        selected: false,
        hidden: false,
        draggable: true,
        data: "text",
        measured: Some(Measured::new(MeasuredCard {
            size: Size {
                width: 100.0,
                height: 100.0,
            },
            handles: vec![
                port(HandleType::Source, Side::Right, 95.0),
                port(HandleType::Target, Side::Left, -5.0),
            ],
        })),
        dragging: false,
    }
}

#[component]
fn Stage() -> Element {
    let flow = use_hook(|| {
        let flow = Flow::new(vec![card("one", 0.0), card("two", 200.0)], 4.0);
        FLOW.set(Some(flow.clone()));
        flow
    });
    let edges = use_hook(|| {
        Rc::new(vec![Rc::new(FlowEdge {
            id: "line".to_owned(),
            label: None,
            source: Rc::from("one"),
            target: Rc::from("two"),
            hidden: false,
            class: Some("own"),
            data: 7,
        })])
    });
    rsx! {
        FlowCanvas {
            flow,
            edges,
            parts: PARTS,
            has_dots: true,
            nodes_connectable: true,
        }
    }
}

/// Changes the second card, and says whose frame and whose content were drawn for it.
fn after(
    page: &mut VirtualDom,
    change: impl FnOnce(&mut FlowNode<&'static str>),
) -> [Vec<String>; 2] {
    FRAMES.take();
    CONTENTS.take();
    let flow = FLOW
        .with_borrow(Clone::clone)
        .expect("the canvas was drawn");
    page.in_runtime(|| {
        flow.change_nodes(|nodes| {
            let mut nodes = nodes.to_vec();
            change(nodes.last_mut().expect("there are two cards"));
            nodes
        });
    });
    page.render_immediate(&mut NoOpMutations);
    [FRAMES.take(), CONTENTS.take()]
}

#[test]
fn a_moving_card_draws_no_other_card_and_no_content() {
    let mut page = VirtualDom::new(Stage);
    page.rebuild_in_place();
    let html = dioxus_ssr::render(&page);
    assert!(html.contains("react-flow__node react-flow__node-word nopan selectable draggable"));
    assert!(html.contains("react-flow__edge react-flow__edge-plain own nopan inactive"));
    assert!(html.contains("M105 L195"), "{html}");

    let two = || vec!["two".to_owned()];
    let nobody = Vec::<String>::new;
    assert_eq!(
        after(&mut page, |card| card.position.x = 300.0),
        [two(), nobody()]
    );
    let html = dioxus_ssr::render(&page);
    assert!(html.contains("translate(300px, 0px)"), "{html}");
    assert!(html.contains("M105 L295"), "{html}");

    assert_eq!(
        after(&mut page, |card| card.selected = true),
        [two(), two()]
    );
    assert_eq!(after(&mut page, |_| ()), [nobody(), nobody()]);
}
