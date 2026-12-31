//! Where marks sit on a board, and which board a stroke or a box belongs to.

use kangentic_shared_content::artifacts::view_zoom::{MIN_ZOOM, clamp_zoom};
use kangentic_shared_content::artifacts::viewer_protocol::{
    VIEWER_MAX_STROKE_POINTS, ViewerInsets, ViewerPoint, ViewerViewState,
};
use kangentic_shared_types::ViewerRect;

use crate::js;
use crate::view_math::{Size, view_at};

const STROKE_MIN_STEP: f64 = 2.0;
const NEAREST_STEPS: u32 = 8;
const SHOW_MARGIN: f64 = 24.0;
/// How wide and high a mark's number badge is.
pub const BADGE_SIZE: f64 = 20.0;

#[must_use]
pub fn point_at(x: f64, y: f64) -> ViewerPoint {
    ViewerPoint {
        x: x.into(),
        y: y.into(),
    }
}

#[must_use]
pub fn rect_at(x: f64, y: f64, width: f64, height: f64) -> ViewerRect {
    ViewerRect {
        x: x.into(),
        y: y.into(),
        width: width.into(),
        height: height.into(),
    }
}

/// To a tenth of a pixel.
pub(crate) fn round_to_tenth(value: f64) -> f64 {
    js::round(value * 10.0) / 10.0
}

/// Adds a point to a stroke, and says whether it did. One too near the last is left out, and so is one
/// past the most a stroke holds.
pub fn append_stroke_point(points: &mut Vec<ViewerPoint>, point: &ViewerPoint) -> bool {
    if points.len() >= VIEWER_MAX_STROKE_POINTS {
        return false;
    }
    let (x, y) = (point.x.get(), point.y.get());
    let near = |last: &ViewerPoint| js::hypot(x - last.x.get(), y - last.y.get()) < STROKE_MIN_STEP;
    if points.last().is_some_and(near) {
        return false;
    }
    points.push(point_at(round_to_tenth(x), round_to_tenth(y)));
    true
}

/// The part of a rectangle that is on the board.
#[must_use]
pub fn clip_to_board(rect: &ViewerRect, board: Size) -> ViewerRect {
    let clamp = |value: f64, most: f64| js::min(js::max(value, 0.0), most);
    let x = clamp(rect.x.get(), board.width);
    let y = clamp(rect.y.get(), board.height);
    rect_at(
        x,
        y,
        clamp(rect.x.get() + rect.width.get(), board.width) - x,
        clamp(rect.y.get() + rect.height.get(), board.height) - y,
    )
}

fn on_board(point: &ViewerPoint, board: Size) -> bool {
    let (x, y) = (point.x.get(), point.y.get());
    x >= 0.0 && y >= 0.0 && x <= board.width && y <= board.height
}

fn segment_on_board(
    start: &ViewerPoint,
    end: &ViewerPoint,
    board: Size,
) -> Option<[ViewerPoint; 2]> {
    let (start_x, start_y) = (start.x.get(), start.y.get());
    let delta_x = end.x.get() - start_x;
    let delta_y = end.y.get() - start_y;
    let mut enter = 0.0;
    let mut leave = 1.0;
    let edges = [
        (-delta_x, start_x),
        (delta_x, board.width - start_x),
        (-delta_y, start_y),
        (delta_y, board.height - start_y),
    ];
    for (direction, room) in edges {
        if direction == 0.0 {
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let crossing = room / direction;
        if direction < 0.0 {
            enter = js::max(enter, crossing);
        } else {
            leave = js::min(leave, crossing);
        }
        if enter > leave {
            return None;
        }
    }
    let at = |fraction: f64| point_at(start_x + fraction * delta_x, start_y + fraction * delta_y);
    Some([at(enter), at(leave)])
}

fn point_nearest_board(stroke: &[ViewerPoint], first: ViewerPoint, board: Size) -> ViewerPoint {
    let area = rect_at(0.0, 0.0, board.width, board.height);
    let mut nearest = first;
    let mut nearest_distance = distance_to_rect(&nearest, &area);
    for ends in stroke.windows(2) {
        let [from, to] = ends else { continue };
        for step in 1..=NEAREST_STEPS {
            let fraction = f64::from(step) / f64::from(NEAREST_STEPS);
            let between = |start: f64, end: f64| start + (end - start) * fraction;
            let point = point_at(
                between(from.x.get(), to.x.get()),
                between(from.y.get(), to.y.get()),
            );
            let distance = distance_to_rect(&point, &area);
            if distance < nearest_distance {
                nearest = point;
                nearest_distance = distance;
            }
        }
    }
    nearest
}

/// Each stroke's part on the board, or its nearest point when none of it is.
#[must_use]
pub fn strokes_on_board(strokes: &[Vec<ViewerPoint>], board: Size) -> Vec<Vec<ViewerPoint>> {
    let shown_part = |stroke: &Vec<ViewerPoint>| {
        let mut shown: Vec<ViewerPoint> = match stroke.as_slice() {
            [only] if on_board(only, board) => vec![*only],
            _ => Vec::new(),
        };
        for ends in stroke.windows(2) {
            if let [start, end] = ends {
                shown.extend(segment_on_board(start, end, board).into_iter().flatten());
            }
        }
        match stroke.first() {
            Some(first) if shown.is_empty() => vec![point_nearest_board(stroke, *first, board)],
            _ => shown,
        }
    };
    strokes.iter().map(shown_part).collect()
}

/// Where a mark's badges go: one for each part, but none on top of another.
#[must_use]
pub fn badge_spots(parts: &[ViewerRect], board: Size) -> Vec<ViewerPoint> {
    let mut spots: Vec<ViewerPoint> = Vec::new();
    for part in parts {
        let shown = clip_to_board(part, board);
        let covers = spots.iter().any(|spot| {
            (spot.x.get() - shown.x.get()).abs() < BADGE_SIZE
                && (spot.y.get() - shown.y.get()).abs() < BADGE_SIZE
        });
        if !covers {
            spots.push(ViewerPoint {
                x: shown.x,
                y: shown.y,
            });
        }
    }
    spots
}

/// The view that shows a box of the canvas whole, or `None` when it already does.
#[must_use]
pub fn view_showing(
    view: &ViewerViewState,
    shown_box: &ViewerRect,
    viewport: Size,
    insets: &ViewerInsets,
) -> Option<ViewerViewState> {
    let left = SHOW_MARGIN;
    let right = viewport.width - SHOW_MARGIN;
    let top = insets.top.get() + SHOW_MARGIN;
    let bottom = viewport.height - insets.bottom.get() - SHOW_MARGIN;
    if right <= left || bottom <= top {
        return None;
    }
    let zoom = view.zoom.get();
    let (x, y) = (shown_box.x.get(), shown_box.y.get());
    let (width, height) = (shown_box.width.get(), shown_box.height.get());
    let shown_left = view.x.get() + x * zoom;
    let shown_top = view.y.get() + y * zoom;
    let shown = shown_left >= left - 1.0
        && shown_top >= top - 1.0
        && shown_left + width * zoom <= right + 1.0
        && shown_top + height * zoom <= bottom + 1.0;
    if shown {
        return None;
    }
    let fitting = js::min(
        js::min(zoom, (right - left) / js::max(width, 1.0)),
        (bottom - top) / js::max(height, 1.0),
    );
    let zoom = clamp_zoom(fitting, js::min(MIN_ZOOM, zoom));
    Some(view_at(
        js::round((left + right) / 2.0 - (x + width / 2.0) * zoom),
        js::round((top + bottom) / 2.0 - (y + height / 2.0) * zoom),
        zoom,
    ))
}

#[must_use]
pub fn view_centered_on(
    view: &ViewerViewState,
    point: &ViewerPoint,
    canvas: Size,
) -> ViewerViewState {
    let zoom = view.zoom.get();
    view_at(
        canvas.width / 2.0 - point.x.get() * zoom,
        canvas.height / 2.0 - point.y.get() * zoom,
        zoom,
    )
}

fn distance_to_rect(point: &ViewerPoint, rect: &ViewerRect) -> f64 {
    let outside =
        |at: f64, start: f64, size: f64| js::max(js::max(start - at, 0.0), at - (start + size));
    js::hypot(
        outside(point.x.get(), rect.x.get(), rect.width.get()),
        outside(point.y.get(), rect.y.get(), rect.height.get()),
    )
}

/// The first board a stroke touches, or the one nearest its start. `None` without a board or a point.
#[must_use]
pub fn stroke_board(points: &[ViewerPoint], boards: &[ViewerRect]) -> Option<usize> {
    let start = points.first()?;
    let touched = |point| {
        boards
            .iter()
            .position(|rect| distance_to_rect(point, rect) == 0.0)
    };
    points
        .iter()
        .find_map(touched)
        .or_else(|| nearest_board(start, boards))
}

/// The board a box starts on, else the one it covers most of, else the one nearest its start.
#[must_use]
pub fn box_board(start: &ViewerPoint, drawn: &ViewerRect, boards: &[ViewerRect]) -> Option<usize> {
    let under = boards
        .iter()
        .position(|rect| distance_to_rect(start, rect) == 0.0);
    if under.is_some() {
        return under;
    }
    let shared = |start: f64, size: f64, other_start: f64, other_size: f64| {
        js::min(start + size, other_start + other_size) - js::max(start, other_start)
    };
    let mut most = None;
    let mut most_area = 0.0;
    for (index, rect) in boards.iter().enumerate() {
        let width = shared(
            rect.x.get(),
            rect.width.get(),
            drawn.x.get(),
            drawn.width.get(),
        );
        let height = shared(
            rect.y.get(),
            rect.height.get(),
            drawn.y.get(),
            drawn.height.get(),
        );
        let area = if width > 0.0 && height > 0.0 {
            width * height
        } else {
            0.0
        };
        if area > most_area {
            most = Some(index);
            most_area = area;
        }
    }
    most.or_else(|| nearest_board(start, boards))
}

#[must_use]
pub fn nearest_board(point: &ViewerPoint, boards: &[ViewerRect]) -> Option<usize> {
    let mut nearest = None;
    let mut nearest_distance = f64::INFINITY;
    for (index, rect) in boards.iter().enumerate() {
        let distance = distance_to_rect(point, rect);
        if distance < nearest_distance {
            nearest = Some(index);
            nearest_distance = distance;
        }
    }
    nearest
}

#[must_use]
pub fn ease_out_cubic(progress: f64) -> f64 {
    let clamped = js::min(js::max(progress, 0.0), 1.0);
    1.0 - js::cube(1.0 - clamped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::{Case, load};

    fn cases(name: &str) -> Vec<Case> {
        load(env!("CARGO_MANIFEST_DIR"), name)
    }

    fn size(case: &Case, first: usize) -> Size {
        Size::new(case.argument(first), case.argument(first + 1))
    }

    /// The original answers -1 for no board.
    fn index_of(found: Option<usize>) -> i64 {
        found.map_or(-1, |index| i64::try_from(index).unwrap())
    }

    #[test]
    fn adds_a_point_to_a_stroke() {
        for case in cases("append-stroke-point") {
            let mut points = case.argument::<Vec<ViewerPoint>>(0);
            append_stroke_point(&mut points, &case.argument(1));
            case.assert_returns(&points);
        }
        for case in cases("append-stroke-point-when-full") {
            let mut points = vec![point_at(0.0, 0.0); case.argument(0)];
            append_stroke_point(&mut points, &point_at(50.0, 50.0));
            case.assert_returns(&points.len());
        }
    }

    #[test]
    fn keeps_marks_on_their_board() {
        for case in cases("clip-to-board") {
            case.assert_returns(&clip_to_board(&case.argument(0), size(&case, 1)));
        }
        for case in cases("strokes-on-board") {
            let strokes = case.argument::<Vec<Vec<ViewerPoint>>>(0);
            case.assert_returns(&strokes_on_board(&strokes, size(&case, 1)));
        }
        for case in cases("badge-spots") {
            let parts = case.argument::<Vec<ViewerRect>>(0);
            case.assert_returns(&badge_spots(&parts, size(&case, 1)));
        }
    }

    #[test]
    fn moves_the_view_to_a_mark() {
        for case in cases("view-showing") {
            case.assert_returns(&view_showing(
                &case.argument(0),
                &case.argument(1),
                size(&case, 2),
                &case.argument(4),
            ));
        }
        for case in cases("view-centered-on") {
            case.assert_returns(&view_centered_on(
                &case.argument(0),
                &case.argument(1),
                size(&case, 2),
            ));
        }
        for case in cases("ease-out-cubic") {
            case.assert_returns(&ease_out_cubic(case.argument(0)));
        }
    }

    #[test]
    fn finds_the_board_of_a_mark() {
        for case in cases("stroke-board") {
            let points = case.argument::<Vec<ViewerPoint>>(0);
            let boards = case.argument::<Vec<ViewerRect>>(1);
            case.assert_returns(&index_of(stroke_board(&points, &boards)));
        }
        for case in cases("box-board") {
            let boards = case.argument::<Vec<ViewerRect>>(2);
            case.assert_returns(&index_of(box_board(
                &case.argument(0),
                &case.argument(1),
                &boards,
            )));
        }
        for case in cases("nearest-board") {
            let boards = case.argument::<Vec<ViewerRect>>(1);
            case.assert_returns(&index_of(nearest_board(&case.argument(0), &boards)));
        }
    }
}
