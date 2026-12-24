//! The arithmetic of the canvas beside what the canvas library answers. `fixtures/record/flow.ts` has the inputs.

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::js;
use kangentic_ui_workflows::flow::geometry::{
    Glide, MIN_ZOOM, Rect, Size, Viewport, auto_pan, bezier_path, overlapping_area, viewport_for_bounds,
};
use kangentic_ui_workflows::workflow_layout::Point;
use serde_json::json;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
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
        let places = [0.0, 0.1, 0.5, 0.9, 1.0].map(|time| {
            let Viewport { x, y, zoom } = glide.at(time);
            [x, y, zoom].map(|value| js::round(value * 1e6))
        });
        case.assert_returns(&places);
    }
}
