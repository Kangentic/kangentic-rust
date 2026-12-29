//! A browser can hand over any number: a frame with no size, a scale of zero, a list millions of pixels long. None of them may
//! end in a panic, and a finite question has a finite answer.

use kangentic_drag::collision::{
    CollisionInput, Target, closest_center, closest_corners, pointer_within, rect_intersection,
};
use kangentic_drag::keyboard::{Arrow, KeyboardInput, ListPlace, step_to};
use kangentic_drag::scrolling::{Intent, Scroller, edge_scroll, follow_with_scroll};
use kangentic_drag::sorting::{array_move, displacement};
use kangentic_drag::{AutoScroll, Direction, Point, Rect, scaled_transform_text};
use proptest::prelude::*;

fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        4 => -5000.0..5000.0_f64,
        1 => Just(0.0),
        1 => Just(-0.0),
        2 => any::<f64>(),
        1 => Just(f64::NAN),
        1 => Just(f64::INFINITY),
        1 => Just(f64::NEG_INFINITY),
    ]
}

fn point() -> impl Strategy<Value = Point> {
    (number(), number()).prop_map(|(x, y)| Point::new(x, y))
}

fn rect() -> impl Strategy<Value = Rect> {
    (number(), number(), number(), number()).prop_map(|(left, top, width, height)| Rect {
        left,
        top,
        width,
        height,
    })
}

fn arrow() -> impl Strategy<Value = Arrow> {
    prop_oneof![
        Just(Arrow::Up),
        Just(Arrow::Down),
        Just(Arrow::Left),
        Just(Arrow::Right)
    ]
}

fn scroller() -> impl Strategy<Value = Scroller> {
    (rect(), point(), point(), point()).prop_map(|(rect, inner, offset, limit)| Scroller {
        rect,
        inner,
        offset,
        limit,
    })
}

proptest! {
    #[test]
    fn every_target_is_answered_at_most_once(
        dragged in rect(), rects in prop::collection::vec(rect(), 0..12), pointer in prop::option::of(point()),
    ) {
        let targets: Vec<Target> = rects
            .iter()
            .enumerate()
            .map(|(index, rect)| Target { id: format!("{index}").into(), rect: *rect })
            .collect();
        let input = CollisionInput { active: "0".into(), dragged, targets, pointer };
        prop_assert_eq!(closest_center(&input).len(), rects.len());
        prop_assert_eq!(closest_corners(&input).len(), rects.len());
        prop_assert!(pointer_within(&input).len() <= rects.len());
        prop_assert!(rect_intersection(&input).len() <= rects.len());
        let place_of = |id: &str| Some(ListPlace { list: 0, index: id.parse().ok()? });
        for arrow in [Arrow::Up, Arrow::Down, Arrow::Left, Arrow::Right] {
            let _ = step_to(arrow, &KeyboardInput {
                active: &input.active,
                over: input.targets.last().map(|target| &target.id),
                dragged,
                targets: &input.targets,
                place_of: &place_of,
                scrolls_apart: &|_| false,
            });
        }
    }

    /// Also with places that are not in the list.
    #[test]
    fn a_list_makes_room_whatever_is_in_it(
        rects in prop::collection::vec(prop::option::of(rect()), 0..8), dragged in prop::option::of(rect()),
        active in 0..10_usize, over in 0..10_usize, index in 0..10_usize,
    ) {
        for direction in [Direction::Vertical, Direction::Horizontal] {
            if let Some(by) = displacement(direction, &rects, dragged, active, over, index) {
                prop_assert!(!scaled_transform_text(by, by.x, by.y).is_empty());
            }
        }
        let places: Vec<usize> = (0..rects.len()).collect();
        let mut moved = array_move(&places, active, over);
        moved.sort_unstable();
        prop_assert_eq!(moved, places);
    }

    #[test]
    fn a_list_scrolls_by_any_number(
        pointer in point(), to in point(), arrow in arrow(), scrollers in prop::collection::vec(scroller(), 0..4),
        edge in point(), acceleration in number(),
    ) {
        let mut intent = Intent::default();
        intent.note(pointer, to);
        let settings = AutoScroll { enabled: true, edge, acceleration };
        for scroller in &scrollers {
            let _ = edge_scroll(pointer, scroller, settings, intent);
        }
        let _ = follow_with_scroll(arrow, pointer, to, &scrollers);
    }
}
