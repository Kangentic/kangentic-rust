//! The arithmetic of the canvas beside what the canvas library answers. `fixtures/record.ts` has the inputs.

use kangentic_flow_canvas::geometry::{
    CardPorts, Glide, HandleBounds, MIN_ZOOM, Point, Rect, Side, Size, Viewport, Wheel, auto_pan,
    bezier_path, bounds_of, closest_handle, ease_in_out, is_in_view, overlapping_area,
    viewport_for_bounds,
};
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::js;
use serde::Deserialize;
use serde_json::json;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

/// As the recording has it: the last digits differ between the two languages.
fn rounded(Viewport { x, y, zoom }: Viewport) -> [f64; 3] {
    [x, y, zoom].map(|value| js::round(value * 1e6))
}

#[test]
fn a_workflow_is_fitted_into_the_canvas() {
    for case in cases("flow-fit") {
        let (bounds, size): (Rect, Size) = (case.argument(0), case.argument(1));
        case.assert_returns(&viewport_for_bounds(
            bounds,
            size,
            MIN_ZOOM,
            case.argument(2),
            6.5,
        ));
    }
}

#[test]
fn a_box_goes_around_all_cards() {
    for case in cases("flow-bounds") {
        let boxes: Vec<Rect> = case.argument(0);
        case.assert_returns(&bounds_of(boxes));
    }
    // The library gives an empty box here, and shows nothing for it. Here nothing is asked of it.
    assert_eq!(bounds_of([]), None);
}

#[test]
fn a_line_comes_in_at_the_other_side() {
    for case in cases("flow-opposite") {
        let side: Side = case.argument(0);
        case.assert_returns(&side.opposite());
        case.assert_returns(&side.opposite().as_str());
    }
}

#[test]
fn a_line_meets_the_edge_of_a_port() {
    for case in cases("flow-line-end") {
        let port: HandleBounds = case.argument(0);
        case.assert_returns(&port.line_end(case.argument(1)));
    }
}

#[test]
fn the_canvas_moves_near_its_edge() {
    for case in cases("flow-auto-pan") {
        case.assert_returns(&auto_pan(case.argument(0), case.argument(1)));
    }
}

#[test]
fn a_point_is_found_on_the_screen_and_on_the_canvas() {
    for case in cases("flow-points") {
        let point: Point = case.argument(0);
        let viewport: Viewport = case.argument(1);
        case.assert_returns(
            &json!({ "canvas": viewport.to_canvas(point), "screen": viewport.to_screen(point) }),
        );
    }
}

#[test]
fn two_boxes_share_an_area() {
    for case in cases("flow-overlap") {
        case.assert_returns(&overlapping_area(case.argument(0), case.argument(1)));
    }
}

#[test]
fn a_new_link_bends_from_port_to_pointer() {
    for case in cases("flow-bezier") {
        let path = bezier_path(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&path);
    }
}

#[test]
fn a_moving_canvas_takes_the_same_way() {
    for case in cases("flow-glide") {
        let glide = Glide::new(case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&[0.0, 0.1, 0.5, 0.9, 1.0].map(|time| rounded(glide.at(time))));
    }
    for case in cases("flow-ease") {
        case.assert_returns(&ease_in_out(case.argument(0)));
    }
}

#[derive(Deserialize)]
struct RecordedCard {
    key: String,
    rect: Rect,
    handles: Vec<HandleBounds>,
}

#[test]
fn a_link_finds_the_closest_port() {
    for case in cases("flow-closest-port") {
        let cards: Vec<RecordedCard> = case.argument(1);
        let ports = cards.iter().map(|card| CardPorts {
            key: &card.key,
            rect: card.rect,
            handles: &card.handles,
        });
        let found = closest_handle(case.argument(0), ports, ("a", None));
        case.assert_returns(
            &found.map(|(card, port)| json!({ "card": card, "type": port.handle_type.as_str() })),
        );
    }
}

#[test]
fn the_wheel_moves_the_canvas_and_zooms_at_the_pointer() {
    for case in cases("flow-wheel") {
        let wheel: Wheel = case.argument(0);
        let viewport: Viewport = case.argument(1);
        let pointer: Point = case.argument(2);
        let is_mac: bool = case.argument(3);
        let after = if wheel.ctrl_key {
            Viewport::holding(
                wheel.zoomed(viewport.zoom, is_mac),
                pointer,
                viewport.to_canvas(pointer),
            )
        } else {
            wheel.panned(viewport, is_mac)
        };
        case.assert_returns(&rounded(after));
    }
}

#[test]
fn a_card_that_shows_in_part_is_in_view() {
    for case in cases("flow-in-view") {
        case.assert_returns(&is_in_view(
            case.argument(0),
            case.argument(1),
            case.argument(2),
        ));
    }
}
