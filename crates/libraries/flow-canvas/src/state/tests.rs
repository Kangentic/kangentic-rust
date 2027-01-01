//! What the canvas answers the page around it, without a page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_page::faults::Faults;

use super::super::geometry::{HandleBounds, HandleType, Point, Rect, Side, Size, Viewport};
use super::super::gestures::{is_port, port_id};
use super::{
    Connection, Dots, Flow, FlowEvents, FlowNode, Measured, MeasuredCard, PortName, layer_style,
    length_of, reseeded,
};

type Card = FlowNode<Rc<str>>;

/// Runs `test` where signals and callbacks can be made. Not inside a component: Dioxus catches a panic there, and a
/// claim that fails would show nowhere.
fn on_a_page(test: fn()) {
    let mut page = VirtualDom::new(VNode::empty);
    page.rebuild_in_place();
    page.in_scope(ScopeId::APP, test);
}

#[test]
#[should_panic(expected = "it shows")]
fn a_claim_that_fails_on_a_page_shows() {
    on_a_page(|| panic!("it shows"));
}

#[test]
fn a_canvas_that_is_put_nowhere_says_so() {
    on_a_page(|| {
        let told = Rc::new(RefCell::new(Vec::new()));
        let heard = Rc::clone(&told);
        provide_context(Faults::new(move |part, fault| {
            heard.borrow_mut().push((part, fault));
        }));
        let flow = Flow::<Rc<str>>::new(Vec::new(), 0.0);
        flow.draw_at(Viewport::default());
        flow.draw_at(Viewport {
            x: 4.0,
            y: 0.0,
            zoom: f64::NAN,
        });
        assert_eq!(*told.borrow(), [("flow_canvas", "place_not_finite")]);
    });
}

const SIZE: Size = Size {
    width: 256.0,
    height: 150.0,
};

fn port(handle_type: HandleType, id: Option<&str>) -> HandleBounds {
    HandleBounds {
        id: id.map(str::to_owned),
        handle_type,
        position: Side::Left,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 12.0,
            height: 12.0,
        },
    }
}

fn measured() -> Measured {
    Measured::new(MeasuredCard {
        size: SIZE,
        handles: vec![
            port(HandleType::Source, None),
            port(HandleType::Source, Some("more")),
            port(HandleType::Target, Some("\u{5de}\u{5e2}\u{5dc}\u{5d4}")),
        ],
    })
}

fn card(id: &str, x: f64) -> Card {
    FlowNode {
        id: Rc::from(id),
        position: Point { x, y: 0.0 },
        selected: false,
        hidden: false,
        draggable: true,
        data: Rc::from(id),
        measured: Some(measured()),
        dragging: false,
    }
}

fn unmeasured(id: &str, x: f64) -> Card {
    Card {
        measured: None,
        ..card(id, x)
    }
}

fn connection() -> Connection {
    Connection {
        from: PortName {
            key: Rc::from("one"),
            id: None,
            handle_type: HandleType::Source,
        },
        from_point: Point::default(),
        from_side: Side::Right,
        pointer: Point::default(),
        to_point: Point::default(),
        to_side: Side::Left,
        to: None,
        is_valid: None,
    }
}

#[test]
fn the_cards_are_read_and_changed() {
    on_a_page(|| {
        let flow = Flow::new(vec![card("one", 5.0), card("\u{65e5}\u{672c}", 300.0)], 4.0);
        assert_eq!(flow.position_of("one"), Some(Point { x: 5.0, y: 0.0 }));
        assert_eq!(flow.position_of("nobody"), None);
        assert_eq!(flow.peek_nodes().len(), 2);
        flow.change_nodes(|nodes| nodes.iter().rev().cloned().collect());
        let ids: Vec<_> = flow.peek_nodes().into_iter().map(|node| node.id).collect();
        assert_eq!(
            ids.iter().map(|id| &**id).collect::<Vec<_>>(),
            ["\u{65e5}\u{672c}", "one"]
        );
        flow.change_node("one", |node| node.position.x = 7.0);
        flow.change_node("nobody", |node| node.position.x = 9.0);
        assert_eq!(flow.position_of("one"), Some(Point { x: 7.0, y: 0.0 }));
        assert_eq!(
            flow.position_of("\u{65e5}\u{672c}"),
            Some(Point { x: 300.0, y: 0.0 })
        );
        let another = Flow::new(flow.peek_nodes(), 4.0);
        assert!(flow == flow.clone());
        assert!(flow != another);
    });
}

#[test]
fn all_cards_that_show_have_to_be_measured() {
    on_a_page(|| {
        let flow = Flow::new(Vec::new(), 4.0);
        assert!(!flow.is_initialized(), "with no card");
        flow.change_nodes(|_| vec![card("one", 0.0), unmeasured("two", 0.0)]);
        assert!(!flow.is_initialized());
        flow.change_node("two", |node| node.hidden = true);
        assert!(flow.is_initialized());
        flow.change_node("two", |node| {
            node.hidden = false;
            node.measured = Some(measured());
        });
        assert!(flow.is_initialized());
    });
}

#[test]
fn a_link_says_where_it_comes_from() {
    on_a_page(|| {
        let flow = Flow::new(vec![card("one", 0.0)], 4.0);
        assert_eq!(flow.linking_from(), None);
        assert_eq!(flow.connection(), None);
        let mut link = flow.connection;
        link.set(Some(connection()));
        assert_eq!(flow.linking_from().as_deref(), Some("one"));
        assert_eq!(flow.connection(), Some(connection()));
        let before = *flow.moved_under_link.peek();
        flow.place(Viewport::default());
        assert_eq!(*flow.moved_under_link.peek(), before + 1);
        link.set(None);
        flow.place(Viewport::default());
        assert_eq!(*flow.moved_under_link.peek(), before + 1);
    });
}

/// The library answers this for one box in `flow-fit`.
const FITTED: Viewport = Viewport {
    x: 512.0,
    y: 285.0,
    zoom: 1.0,
};

fn sized(nodes: Vec<Card>) -> Flow<Rc<str>> {
    let flow = Flow::new(nodes, 4.0);
    flow.size.set(Size {
        width: 1280.0,
        height: 720.0,
    });
    flow
}

#[test]
fn the_cards_are_shown_once_they_are_measured() {
    on_a_page(|| {
        let away = Card {
            hidden: true,
            ..card("away", 9000.0)
        };
        let flow = sized(vec![card("one", 0.0), away]);
        flow.fit_when_measured();
        assert!(!flow.is_fit_waiting.get());
        assert_eq!(flow.viewport(), FITTED);

        let flow = sized(vec![card("one", 0.0), unmeasured("two", 9000.0)]);
        flow.fit_when_measured();
        assert!(flow.is_fit_waiting.get());
        assert_eq!(flow.viewport(), Viewport::default());
        // Asked for, it shows those that have a size.
        flow.fit_view(0.0);
        assert_eq!(flow.viewport(), FITTED);
    });
}

#[test]
fn with_no_card_the_canvas_stays_where_it_is() {
    on_a_page(|| {
        let flow = sized(Vec::new());
        let somewhere = Viewport {
            x: 3.0,
            y: 4.0,
            zoom: 1.5,
        };
        flow.place(somewhere);
        flow.fit_view(0.0);
        flow.fit_when_measured();
        assert_eq!(flow.viewport(), somewhere);
    });
}

#[test]
fn a_card_out_of_sight_comes_into_the_middle() {
    on_a_page(|| {
        let flow = sized(vec![card("near", 0.0), card("far", 5000.0)]);
        flow.bring_into_view("near");
        flow.bring_into_view("nobody");
        assert_eq!(flow.viewport(), Viewport::default());
        flow.bring_into_view("far");
        let middle = flow.viewport().to_canvas(Point { x: 640.0, y: 360.0 });
        assert_eq!(middle, Point { x: 5128.0, y: 75.0 });
        assert!((flow.viewport().zoom - 1.0).abs() < f64::EPSILON);
    });
}

#[test]
fn nothing_of_a_canvas_that_went_away_is_kept() {
    on_a_page(|| {
        let flow = sized(vec![card("one", 0.0), card("far", 5000.0)]);
        let place = Point { x: 1.0, y: 2.0 };
        flow.last_places.borrow_mut().insert(Rc::from("one"), place);
        flow.end();
        assert!(flow.last_places.borrow().is_empty());
    });
}

fn moved_text(direction: &str, x: f64, y: f64) -> String {
    format!("{direction} {x} {y}")
}

#[test]
fn the_arrow_keys_move_the_chosen_card() {
    on_a_page(|| {
        let chosen = Card {
            selected: true,
            ..card("one", 0.25)
        };
        let fixed = Card {
            selected: true,
            draggable: false,
            ..card("fixed", 0.0)
        };
        let flow = Flow::new(vec![chosen, card("two", 0.0), fixed], 4.0);
        let step = |key, is_large| flow.step_card("one", key, is_large, moved_text);
        for (key, is_large, place, said) in [
            ("ArrowRight", false, (5.25, 0.0), "right 5 0"),
            ("ArrowDown", true, (5.25, 20.0), "down 5 20"),
            ("ArrowLeft", true, (-14.75, 20.0), "left -14 20"),
            ("ArrowUp", false, (-14.75, 15.0), "up -14 15"),
        ] {
            assert!(step(key, is_large));
            let (x, y) = place;
            assert_eq!(flow.position_of("one"), Some(Point { x, y }));
            assert_eq!(*flow.announcement.peek(), said);
        }
        flow.change_node("one", |node| node.dragging = true);
        assert!(step("ArrowUp", false));
        // It loses the look that a drag with a second finger left it.
        assert_eq!(flow.with_node("one", |node| node.dragging), Some(false));
        flow.change_node("one", |node| node.position = Point { x: -5.5, y: 0.0 });
        assert!(step("ArrowRight", false));
        assert_eq!(
            *flow.announcement.peek(),
            "right 0 0",
            "and never minus zero"
        );
        assert!(!step("Home", false));
        for id in ["two", "fixed", "nobody"] {
            assert!(!flow.step_card(id, "ArrowUp", false, moved_text), "{id}");
        }
        assert_eq!(flow.position_of("two"), Some(Point::default()));
    });
}

#[test]
fn the_page_is_told_once_it_listens() {
    on_a_page(|| {
        let flow = Flow::new(vec![card("one", 0.0)], 4.0);
        let clicks = Rc::new(Cell::new(0));
        flow.tell(|_| clicks.set(clicks.get() + 1));
        assert_eq!(clicks.get(), 0);
        flow.hear(FlowEvents {
            on_node_click: Callback::new(|_| ()),
            on_node_double_click: Callback::new(|_| ()),
            on_node_context_menu: Callback::new(|_| ()),
            on_pane_click: Callback::new(|()| ()),
            on_drag_start: Callback::new(|()| ()),
            on_drag_stop: Callback::new(|_| ()),
            on_connect: Callback::new(|_| ()),
            is_valid_connection: Callback::new(|_| true),
            on_measured: Callback::new(|_| ()),
        });
        flow.tell(|_| clicks.set(clicks.get() + 1));
        assert_eq!(clicks.get(), 1);
    });
}

#[test]
fn a_card_finds_its_ports() {
    let card = card("one", 10.0);
    let id_of = |handle: Option<&HandleBounds>| handle.and_then(|handle| handle.id.clone());
    assert_eq!(
        card.handle(HandleType::Source, None),
        Some(&port(HandleType::Source, None))
    );
    assert_eq!(
        id_of(card.handle(HandleType::Source, Some("more"))).as_deref(),
        Some("more")
    );
    assert_eq!(card.handle(HandleType::Target, Some("more")), None);
    assert!(card.handle(HandleType::Target, None).is_some());
    assert_eq!(card.rect().width.to_bits(), SIZE.width.to_bits());
    assert_eq!(card.rect().height.to_bits(), SIZE.height.to_bits());

    let bare = unmeasured("bare", 10.0);
    assert!(bare.handles().is_empty());
    assert_eq!(
        bare.rect(),
        Rect {
            x: 10.0,
            y: 0.0,
            width: 0.0,
            height: 0.0
        }
    );
}

/// By what the original's `reseedNodes` states: its place in the app keeps it out of the recorder.
#[test]
fn cards_that_are_read_again_keep_what_they_measured() {
    let is_same = |one: &Rc<str>, other: &Rc<str>| one == other;
    let current = [
        Card {
            dragging: true,
            ..card("one", 0.0)
        },
        card("two", 1.0),
        card("gone", 2.0),
    ];
    let derived = [
        Card {
            data: Rc::from("other"),
            ..unmeasured("two", 8.0)
        },
        unmeasured("new", 3.0),
        Card {
            selected: true,
            ..unmeasured("one", 9.0)
        },
    ];
    let next = reseeded(&current, &derived, is_same);
    let [two, new, one] = next.as_slice() else {
        panic!("there are three cards");
    };
    assert_eq!((&*two.id, &*new.id, &*one.id), ("two", "new", "one"));
    assert_eq!(*new, derived[1]);
    assert_eq!(
        (one.position.x, one.selected, one.dragging),
        (9.0, true, true)
    );
    assert_eq!(one.measured, current[0].measured);
    assert!(Rc::ptr_eq(&one.data, &current[0].data));
    assert_eq!((&*two.data, two.position.x), ("other", 8.0));
    assert_eq!(two.measured, current[1].measured);
    // One that nothing changed is the same card.
    let again: Vec<Card> = next
        .iter()
        .map(|node| Card {
            data: Rc::from(&*node.data),
            measured: None,
            ..node.clone()
        })
        .collect();
    assert_eq!(reseeded(&next, &again, is_same), next);
    assert_eq!(reseeded(&next, &[], is_same), []);
}

#[test]
fn a_measure_is_only_equal_to_itself() {
    let one = measured();
    assert_eq!(one, one.clone());
    assert_ne!(one, measured());
    assert_eq!(one.size, SIZE);
}

#[test]
fn a_port_has_the_name_the_library_gives_it() {
    let port = PortName {
        key: Rc::from("one"),
        id: Some("more".to_owned()),
        handle_type: HandleType::Target,
    };
    assert!(is_port(&port, "one", Some("more"), HandleType::Target));
    assert!(!is_port(&port, "two", Some("more"), HandleType::Target));
    assert!(!is_port(&port, "one", None, HandleType::Target));
    assert!(!is_port(&port, "one", Some("more"), HandleType::Source));
    assert_eq!(port_id("a", None, HandleType::Source), "1-a-null-source");
    assert_eq!(port_id("a", Some("b"), HandleType::Target), "1-a-b-target");
}

#[test]
fn the_canvas_and_its_dots_are_written_as_the_page_has_them() {
    let at = Viewport {
        x: -30.5,
        y: 47.0,
        zoom: 2.0,
    };
    assert_eq!(
        layer_style(at),
        "transform: translate(-30.5px, 47px) scale(2);"
    );
    let dots = Dots::at(at);
    let numbers = [&dots.x, &dots.y, &dots.gap, &dots.radius].map(String::as_str);
    assert_eq!(numbers, ["-30.5", "7", "40", "1.2"]);
    assert_eq!(dots.transform, "translate(-20,-20)");
}

#[test]
fn a_canvas_without_a_length_counts_as_the_library_takes_it() {
    assert!((length_of(0) - 500.0).abs() < f64::EPSILON);
    assert!((length_of(33) - 33.0).abs() < f64::EPSILON);
}
