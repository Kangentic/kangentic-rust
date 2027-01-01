//! `reading.rs` answers what the functions of `@dnd-kit/core` answer. The recordings are in `fixtures/`.

use kangentic_port_fixtures::{Case, load};
use proptest::prelude::*;

use super::*;

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// `inverseTransform`, with moved, stretched, mirrored and vanished elements.
#[test]
fn where_a_moved_element_would_rest() {
    for case in cases("resting-rect") {
        let (drawn, transform): (Rect, String) = (case.argument(0), case.argument(1));
        let rest =
            moved_by(&transform).map_or(drawn, |moved| at_rest(drawn, moved, || case.argument(2)));
        case.assert_returns(&rest);
    }
}

/// `isScrollable`, with every pair of values a style can have.
#[test]
fn which_overflow_scrolls() {
    for case in cases("can-scroll") {
        let (across, down): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&(scrolls(&across) || scrolls(&down)));
    }
}

/// `hasExceededDistance`: exactly the distance is not yet a drag.
#[test]
fn when_a_press_is_a_drag() {
    for case in cases("goes-far") {
        case.assert_returns(&goes_far(
            case.argument(0),
            case.argument(1),
            case.argument(2),
        ));
    }
}

/// The question of `scrollIntoViewIfNeeded`: touching the edge from outside is outside.
#[test]
fn what_is_outside_the_window() {
    for case in cases("is-outside") {
        case.assert_returns(&is_outside(case.argument(0), case.argument(1)));
    }
}

#[test]
fn an_element_without_a_transform_has_not_moved() {
    for text in [
        "none",
        "",
        "matrix(",
        "matrix(1, 0, 0)",
        "matrix(1, 0, 0, 1, x, 2)",
    ] {
        assert_eq!(moved_by(text), None, "{text}");
    }
}

/// A transform that says something and cannot be read is a fault. No transform is none.
#[test]
fn which_transforms_say_something() {
    for text in ["", "none"] {
        assert!(!says_something(text), "{text}");
    }
    for text in [
        "translate(10px, 4px)",
        "matrix(1, 0, 0)",
        "matrix(1, 0, 0, 1, 3, 4)",
    ] {
        assert!(says_something(text), "{text}");
    }
}

/// Reading `transform-origin` asks the browser once more, and a move alone needs none of it.
#[test]
fn a_move_alone_asks_for_no_origin() {
    let moved = moved_by("matrix(1, 0, 0, 1, 3, 4)").unwrap();
    let rest = at_rest(Rect::default(), moved, || unreachable!());
    assert_eq!((rest.left, rest.top), (-3.0, -4.0));
}

proptest! {
    #[test]
    fn any_text_is_read_without_a_panic(transform in ".{0,60}", numbers in "[-0-9., eE]{0,40}", origin in ".{0,20}") {
        for text in [transform, format!("matrix({numbers})"), format!("matrix3d({numbers})")] {
            if let Some(moved) = moved_by(&text) {
                at_rest(Rect::default(), moved, || origin.clone());
            }
            scrolls(&text);
        }
    }
}
