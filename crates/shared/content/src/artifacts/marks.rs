//! `src/shared/artifacts/artifact-marks.ts`: the boxes around what a note drew on a board.

use kangentic_shared_types::ViewerRect;

use super::viewer_protocol::{ViewerMark, ViewerPoint};
use crate::js::{hypot, max, min};

/// How far a press may move and still be a click.
pub const CLICK_SLOP_PX: f64 = 4.0;

/// Whether a press that began at one place and is now at another is a drag.
#[must_use]
pub fn moved_past_slop(start_x: f64, start_y: f64, x: f64, y: f64) -> bool {
    hypot(x - start_x, y - start_y) >= CLICK_SLOP_PX
}

fn rect(left: f64, top: f64, right: f64, bottom: f64) -> ViewerRect {
    ViewerRect {
        x: left.into(),
        y: top.into(),
        width: (right - left).into(),
        height: (bottom - top).into(),
    }
}

/// Left, top, right and bottom of nothing. Every box around it is that box.
const NOTHING: [f64; 4] = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

fn widen([left, top, right, bottom]: [f64; 4], next: [f64; 4]) -> [f64; 4] {
    [
        min(left, next[0]),
        min(top, next[1]),
        max(right, next[2]),
        max(bottom, next[3]),
    ]
}

fn edges(rect: &ViewerRect) -> [f64; 4] {
    let (x, y) = (rect.x.get(), rect.y.get());
    [x, y, x + rect.width.get(), y + rect.height.get()]
}

/// The box around every point of the strokes, or `None` when they have none.
#[must_use]
pub fn strokes_box(strokes: &[Vec<ViewerPoint>]) -> Option<ViewerRect> {
    let points = strokes.iter().flatten();
    let [left, top, right, bottom] = points.fold(NOTHING, |around, point| {
        let (x, y) = (point.x.get(), point.y.get());
        widen(around, [x, y, x, y])
    });
    left.is_finite().then(|| rect(left, top, right, bottom))
}

/// The box around the boxes, or `None` for none.
#[must_use]
pub fn box_around(rects: &[ViewerRect]) -> Option<ViewerRect> {
    let [left, top, right, bottom] = rects.iter().map(edges).fold(NOTHING, widen);
    (!rects.is_empty()).then(|| rect(left, top, right, bottom))
}

/// Strokes this close belong to one shape: an arrow is a line and a head.
pub const SHAPE_JOIN_PX: f64 = 12.0;

fn boxes_near(first: &ViewerRect, second: &ViewerRect) -> bool {
    let (first, second) = (edges(first), edges(second));
    first[0] - SHAPE_JOIN_PX <= second[2]
        && second[0] - SHAPE_JOIN_PX <= first[2]
        && first[1] - SHAPE_JOIN_PX <= second[3]
        && second[1] - SHAPE_JOIN_PX <= first[3]
}

/// One box for each separate shape the strokes draw.
#[must_use]
pub fn shape_boxes(strokes: &[Vec<ViewerPoint>]) -> Vec<ViewerRect> {
    let mut shapes: Vec<ViewerRect> = Vec::new();
    for stroke in strokes {
        let Some(mut around) = strokes_box(std::slice::from_ref(stroke)) else {
            continue;
        };
        for index in (0..shapes.len()).rev() {
            if boxes_near(&shapes[index], &around) {
                around = box_around(&[shapes.remove(index), around]).unwrap_or(around);
            }
        }
        shapes.push(around);
    }
    // A join can grow a box until it is near a third one.
    while let Some((first, second)) = near_pair(&shapes) {
        let joined = box_around(&[shapes[first], shapes.remove(second)]);
        shapes[first] = joined.unwrap_or(shapes[first]);
    }
    shapes
}

fn near_pair(shapes: &[ViewerRect]) -> Option<(usize, usize)> {
    (0..shapes.len()).find_map(|first| {
        let mut after = first + 1..shapes.len();
        let second = after.find(|second| boxes_near(&shapes[first], &shapes[*second]))?;
        Some((first, second))
    })
}

/// The boxes that each get the note's number: its picked elements, then its shapes.
#[must_use]
pub fn badge_boxes(mark: &ViewerMark) -> Vec<ViewerRect> {
    let mut boxes = mark.rects.clone().unwrap_or_default();
    boxes.extend(mark.strokes.iter().flat_map(|strokes| shape_boxes(strokes)));
    boxes
}

/// The box around everything the note marks.
#[must_use]
pub fn mark_box(mark: &ViewerMark) -> Option<ViewerRect> {
    let mut boxes = mark.rects.clone().unwrap_or_default();
    boxes.extend(mark.strokes.as_deref().and_then(strokes_box));
    box_around(&boxes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn tells_a_drag_from_a_click() {
        for case in load(CRATE, "moved-past-slop") {
            let [start_x, start_y, x, y] = [0, 1, 2, 3].map(|index| case.argument::<f64>(index));
            case.assert_returns(&moved_past_slop(start_x, start_y, x, y));
        }
    }

    #[test]
    fn boxes_what_a_note_drew() {
        for case in load(CRATE, "mark-boxes") {
            let mark: ViewerMark = case.argument(0);
            let strokes = mark.strokes.clone().unwrap_or_default();
            case.assert_returns(&json!({
                "strokes": strokes_box(&strokes),
                "shapes": shape_boxes(&strokes),
                "badges": badge_boxes(&mark),
                "mark": mark_box(&mark),
            }));
        }
    }
}
