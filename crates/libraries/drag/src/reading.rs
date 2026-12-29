//! What the texts and the numbers of the page say about an element. Plain, so a test needs no page for it.

use super::geometry::{Point, Rect};

/// How an element's own transform moves and stretches it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Moved {
    pub x: f64,
    pub y: f64,
    scale_x: f64,
    scale_y: f64,
}

/// Reads a computed `transform`, which is `none` or a matrix. `parseTransform` of the original.
pub(crate) fn moved_by(transform: &str) -> Option<Moved> {
    // How many numbers lie before each of the ones that count.
    let (text, [skip_y, skip_move]) = if let Some(text) = transform.strip_prefix("matrix3d(") {
        (text, [4, 6])
    } else {
        (transform.strip_prefix("matrix(")?, [2, 0])
    };
    let mut parts = text.trim_end_matches(')').split(", ");
    let mut number = |skip: usize| parts.nth(skip)?.parse::<f64>().ok();
    Some(Moved {
        scale_x: number(0)?,
        scale_y: number(skip_y)?,
        x: number(skip_move)?,
        y: number(0)?,
    })
}

/// Whether a computed `transform` says more than that there is none. An element that is not drawn has an empty one.
pub(crate) fn says_something(transform: &str) -> bool {
    !transform.is_empty() && transform != "none"
}

/// Where a drawn element would be without its own transform. `inverseTransform` of the original.
///
/// `origin` reads the computed `transform-origin`, and only a stretched element needs it.
pub(crate) fn at_rest(drawn: Rect, moved: Moved, origin: impl FnOnce() -> String) -> Rect {
    let Moved {
        x,
        y,
        scale_x,
        scale_y,
    } = moved;
    let (mut left, mut top) = (drawn.left - x, drawn.top - y);
    if (scale_x, scale_y) != (1.0, 1.0) {
        let origin = origin();
        let mut parts = origin
            .split(' ')
            .map(|part| part.trim_end_matches("px").parse().unwrap_or(0.0));
        left -= (1.0 - scale_x) * parts.next().unwrap_or(0.0);
        top -= (1.0 - scale_y) * parts.next().unwrap_or(0.0);
    }
    // One that is stretched to nothing keeps its size.
    let unscaled = |size: f64, scale: f64| if scale == 0.0 { size } else { size / scale };
    Rect {
        left,
        top,
        width: unscaled(drawn.width, scale_x),
        height: unscaled(drawn.height, scale_y),
    }
}

/// Whether a computed `overflow-x` or `overflow-y` lets an element scroll.
pub(crate) fn scrolls(overflow: &str) -> bool {
    ["auto", "scroll", "overlay"]
        .iter()
        .any(|way| overflow.contains(way))
}

/// Whether a press has gone so far that it is a drag. `hasExceededDistance` of the original.
pub(crate) fn goes_far(from: Point, to: Point, distance: f64) -> bool {
    from.distance(to) > distance
}

/// Whether nothing of an element is inside the window.
pub(crate) fn is_outside(rect: Rect, window: Rect) -> bool {
    rect.bottom() <= 0.0
        || rect.right() <= 0.0
        || rect.top >= window.height
        || rect.left >= window.width
}

#[cfg(test)]
#[path = "reading_tests.rs"]
mod tests;
