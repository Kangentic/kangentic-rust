//! Numbers that are none, and sizes of nothing: the arithmetic answers, and never fails.

use kangentic_flow_canvas::geometry::{
    CardPorts, Glide, HandleBounds, HandleType, MAX_ZOOM, MIN_ZOOM, Point, Rect, Side, Size,
    Viewport, Wheel, auto_pan, bezier_path, bounds_of, closest_handle, is_in_view,
    viewport_for_bounds,
};
use proptest::prelude::*;

fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        prop::num::f64::ANY,
        -2000.0..2000.0,
        Just(0.0),
        Just(-0.0),
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::MIN),
        Just(f64::MAX),
    ]
}

fn point() -> impl Strategy<Value = Point> {
    (number(), number()).prop_map(|(x, y)| Point { x, y })
}

fn size() -> impl Strategy<Value = Size> {
    (number(), number()).prop_map(|(width, height)| Size { width, height })
}

fn rect() -> impl Strategy<Value = Rect> {
    (point(), size()).prop_map(|(Point { x, y }, Size { width, height })| Rect {
        x,
        y,
        width,
        height,
    })
}

fn viewport() -> impl Strategy<Value = Viewport> {
    (point(), number()).prop_map(|(Point { x, y }, zoom)| Viewport { x, y, zoom })
}

proptest! {
    #[test]
    fn a_wheel_never_leaves_the_zoom_the_canvas_has(
        delta in point(), delta_mode in 0_u32..4, ctrl_key: bool, shift_key: bool,
        pointer in point(), zoom in MIN_ZOOM..=MAX_ZOOM, place in point(), is_held: bool, is_mac: bool,
    ) {
        let wheel = Wheel { delta_x: delta.x, delta_y: delta.y, delta_mode, ctrl_key, shift_key };
        let from = Viewport { x: place.x, y: place.y, zoom };
        if let Some(next) = wheel.turned(from, pointer, is_held, is_mac) {
            prop_assert!(next.zoom.is_nan() || (MIN_ZOOM..=MAX_ZOOM).contains(&next.zoom));
        }
    }

    #[test]
    fn a_fit_never_leaves_the_zoom_it_was_given(cards in prop::collection::vec(rect(), 0..6), size in size()) {
        if let Some(bounds) = bounds_of(cards) {
            let next = viewport_for_bounds(bounds, size, MIN_ZOOM, 1.0, 6.5);
            prop_assert!((MIN_ZOOM..=1.0).contains(&next.zoom), "{next:?}");
        }
    }

    #[test]
    fn a_canvas_never_moves_more_than_a_step(pointer in point(), size in size()) {
        let movement = auto_pan(pointer, size);
        prop_assert!(movement.x.abs() <= 15.0 && movement.y.abs() <= 15.0, "{movement:?}");
    }

    #[test]
    fn everything_else_answers(
        from in viewport(), to in viewport(), size in size(), card in rect(), pointer in point(), eased in number(),
        id in ".*",
    ) {
        let _ = Glide::new(from, to, size).at(eased);
        let _ = is_in_view(card, from, size);
        let path = bezier_path(pointer, Side::Right, Point { x: card.x, y: card.y }, Side::Left);
        prop_assert!(path.starts_with('M'));
        let handles = [HandleBounds { id: Some(id.clone()), handle_type: HandleType::Source, position: Side::Left, rect: card }];
        let ports = [CardPorts { key: &id, rect: card, handles: &handles }];
        prop_assert!(closest_handle(pointer, ports, (&id, Some(&id))).is_none(), "a link never ends where it starts");
    }
}
