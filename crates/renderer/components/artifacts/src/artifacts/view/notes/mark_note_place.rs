//! Where the field for a mark's note stands.

use kangentic_shared_content::artifacts::viewer_protocol::ViewerInsets;

use crate::artifacts::view::overview::overview_layout::OverviewSize;

/// A box in the view, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A place in the view, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
}

impl Spot {
    const fn with(self, size: OverviewSize) -> PlaceBox {
        PlaceBox {
            x: self.x,
            y: self.y,
            width: size.width,
            height: size.height,
        }
    }
}

const GAP: f64 = 14.0;
const EDGE: f64 = 8.0;

fn overlaps(left: &PlaceBox, right: &PlaceBox) -> bool {
    left.x < right.x + right.width
        && right.x < left.x + left.width
        && left.y < right.y + right.height
        && right.y < left.y + left.height
}

/// Puts the field right of its mark, else left, under or over it, off the other marks when a side is free. With no
/// side that has room it covers the mark's right end.
#[must_use]
pub fn place_note_field(
    mark: &PlaceBox,
    field: OverviewSize,
    view: OverviewSize,
    clear: ViewerInsets,
    other_marks: &[PlaceBox],
) -> Spot {
    let top = clear.top.get();
    let max_x = EDGE.max(view.width - field.width - EDGE);
    let max_y = top.max(view.height - clear.bottom.get() - field.height);
    let clamp_x = |x: f64| x.max(EDGE).min(max_x);
    let clamp_y = |y: f64| y.max(top).min(max_y);
    let spots = [
        Spot {
            x: mark.x + mark.width + GAP,
            y: clamp_y(mark.y),
        },
        Spot {
            x: mark.x - field.width - GAP,
            y: clamp_y(mark.y),
        },
        Spot {
            x: clamp_x(mark.x),
            y: mark.y + mark.height + GAP,
        },
        Spot {
            x: clamp_x(mark.x),
            y: mark.y - field.height - GAP,
        },
    ];
    let fits = |spot: &&Spot| {
        spot.x >= EDGE
            && spot.x <= max_x
            && spot.y >= top
            && spot.y <= max_y
            && !overlaps(&spot.with(field), mark)
    };
    let is_free = |spot: &&Spot| {
        !other_marks
            .iter()
            .any(|other| overlaps(&spot.with(field), other))
    };
    spots
        .iter()
        .filter(fits)
        .find(is_free)
        .or_else(|| spots.iter().find(fits))
        .copied()
        .unwrap_or_else(|| Spot {
            x: clamp_x(mark.x + mark.width - field.width - GAP),
            y: clamp_y(mark.y + GAP),
        })
}
