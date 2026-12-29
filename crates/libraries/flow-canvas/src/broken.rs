//! Pointers at no place, fingers nobody saw come down and keys with any name: nothing fails, and nothing grows.

use std::rc::Rc;

use proptest::prelude::*;

use super::dragging::{Dragging, HeldCard};
use super::geometry::{
    HandleBounds, HandleType, MAX_ZOOM, MIN_ZOOM, Point, Rect, Side, Size, Viewport,
};
use super::keys::{HeldKey, KeyStroke, KeyTarget, Modifiers};
use super::linking::{LinkEnd, Linking, SeenPort};
use super::panning::Panning;
use super::pointers::{Area, Pointer};

fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        prop::num::f64::ANY,
        -2000.0..2000.0,
        Just(0.0),
        Just(f64::NAN),
        Just(f64::NEG_INFINITY)
    ]
}

fn point() -> impl Strategy<Value = Point> {
    (number(), number()).prop_map(|(x, y)| Point { x, y })
}

fn pointers() -> impl Strategy<Value = Vec<Pointer>> {
    let pointer = (prop::option::of(0..4), point());
    prop::collection::vec(
        pointer.prop_map(|(finger, client)| Pointer { finger, client }),
        0..5,
    )
}

fn area() -> impl Strategy<Value = Area> {
    (point(), point()).prop_map(|(corner, size)| Area {
        left: corner.x,
        top: corner.y,
        size: Size {
            width: size.x,
            height: size.y,
        },
    })
}

fn viewport() -> impl Strategy<Value = Viewport> {
    (point(), MIN_ZOOM..=MAX_ZOOM).prop_map(|(Point { x, y }, zoom)| Viewport { x, y, zoom })
}

fn modifiers() -> impl Strategy<Value = Modifiers> {
    any::<[bool; 4]>().prop_map(|[ctrl, meta, shift, alt]| Modifiers {
        ctrl,
        meta,
        shift,
        alt,
    })
}

fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        ".{0,12}",
        "(Shift|Control|Meta|Alt)(Left|Right|Leftt)?",
        Just("Space".to_owned())
    ]
}

proptest! {
    #[test]
    fn the_canvas_under_any_hand(
        area in area(), start in viewport(), steps in prop::collection::vec((0..4, pointers(), pointers()), 0..30),
    ) {
        let (mut panning, mut view) = (Panning::default(), start);
        for (does, changed, down) in steps {
            match does {
                0 => {
                    panning.press(changed.len(), &down, area, view);
                    prop_assert!(panning.is_held() || down.is_empty());
                }
                1 => {
                    let moved = panning.go(&changed, &down, area, view.zoom, 4.0);
                    view = moved.map_or(view, |moved| moved.viewport);
                    prop_assert!(view.zoom.is_nan() || (MIN_ZOOM..=MAX_ZOOM).contains(&view.zoom));
                }
                2 => {
                    let ended = panning.lift(&changed, view);
                    prop_assert!(ended.is_none() || !panning.is_held());
                }
                _ => panning.grip_again(view),
            }
        }
    }

    #[test]
    fn a_card_under_any_hand(
        area in area(), start in viewport(), place in point(), client in point(), by in pointers(),
        steps in prop::collection::vec((0..4, pointers(), any::<bool>(), 0_usize..3), 0..30),
    ) {
        let by = by.iter().map(|pointer| pointer.finger).collect();
        let mut drag = Dragging::new(by, area, client, start, None);
        for (does, changed, is_there, fingers) in steps {
            match does {
                0 => {
                    let card = is_there.then_some(HeldCard { position: place, draggable: true });
                    let at = changed.first().map_or(client, |pointer| pointer.client);
                    if let Some(went) = drag.go(at, fingers, card, start, 4.0) {
                        drag.follow(went);
                    }
                }
                1 => {
                    drag.auto_pan(start.zoom, is_there);
                }
                2 => {
                    let is_held = drag.is_held_by(&changed);
                    prop_assert_eq!(drag.lift(&changed).is_some(), is_held);
                    prop_assert!(!drag.is_held_by(&changed));
                }
                _ => {
                    drag.loosen();
                }
            }
        }
    }

    #[test]
    fn a_link_under_any_hand(
        area in area(), view in viewport(), card in point(), key in ".*", id in prop::option::of(".*"),
        clients in prop::collection::vec((point(), any::<bool>()), 0..20),
    ) {
        let rect = Rect { x: card.x, y: card.y, width: card.y, height: card.x };
        let handle = HandleBounds { id, handle_type: HandleType::Source, position: Side::Right, rect };
        let mut link = Linking::new(Rc::from(&*key), handle, card, area, Point::default());
        for (client, may_link) in clients {
            if link.go(client, Some(card)) {
                let end = LinkEnd { is_near: true, may_link, port: None };
                let shown = link.end_at(end, Some(Rc::from("to")), view);
                prop_assert_eq!(shown.is_valid, Some(may_link));
                link.auto_pan();
            }
        }
        if let Some((from, to)) = link.into_link() {
            prop_assert_eq!((&*from, &*to), (&*key, "to"));
        }
    }

    #[test]
    fn a_key_with_any_name(
        steps in prop::collection::vec((0..4, name(), name(), modifiers()), 0..40),
    ) {
        let mut held = HeldKey::new("Space");
        let mut came_down = false;
        for (does, key, code, modifiers) in steps {
            let stroke = KeyStroke { key: &key, code: &code, modifiers };
            match does {
                0 | 1 => {
                    came_down |= key == "Space" || code == "Space";
                    let is_taken = held.press(stroke, KeyTarget::Other);
                    prop_assert!(!is_taken || held.is_held());
                }
                2 => held.release(stroke),
                _ => {
                    came_down = false;
                    held.forget();
                }
            }
            // It can be held with no key down: one that changes its name meanwhile leaves it so, in the library too.
            prop_assert!(came_down || !held.is_held());
        }
        held.forget();
        prop_assert!(!held.has_keys() && !held.is_held());
    }
}

#[test]
fn a_port_that_does_not_say_its_card_is_none() {
    assert_eq!(SeenPort::read(|_| true, None, None), None);
    let open = SeenPort::read(|_| true, Some("one".to_owned()), None);
    assert!(open.is_some_and(|port| port.takes_links));
}
