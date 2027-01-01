//! Where the overview's cards stand, and how far they can be moved.

use kangentic_shared_content::artifacts::viewer_protocol::ViewerViewState;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

pub const CARD_WIDTH: f64 = 240.0;
pub const CARD_GAP: f64 = 12.0;
pub const OVERVIEW_EDGE: f64 = 12.0;
/// How small the cards may get to fit in one view.
pub const MIN_OVERVIEW_FIT_ZOOM: f64 = 0.75;
/// The height the zoom control takes at the bottom right.
pub const ZOOM_CONTROL_ROOM: f64 = 52.0;

/// How the cards are laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverviewLayout {
    pub columns: usize,
    /// The width of all columns, before the zoom.
    pub width: f64,
    pub zoom: f64,
}

/// A width and a height in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OverviewSize {
    pub width: f64,
    pub height: f64,
}

#[expect(clippy::cast_precision_loss, reason = "a count of cards")]
const fn count(value: usize) -> f64 {
    value as f64
}

/// The room to leave under the cards: a full last row has a card in the corner of the zoom control.
#[must_use]
pub const fn room_under(card_count: usize, columns: usize) -> f64 {
    if card_count.is_multiple_of(columns) {
        ZOOM_CONTROL_ROOM
    } else {
        OVERVIEW_EDGE
    }
}

/// The cards at 100%, as many columns as fit.
#[must_use]
pub fn full_size_layout(view_width: f64) -> OverviewLayout {
    let width = view_width - OVERVIEW_EDGE * 2.0;
    let fitting = ((width + CARD_GAP) / (CARD_WIDTH + CARD_GAP))
        .floor()
        .max(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number of columns, at least one"
    )]
    let columns = fitting as usize;
    OverviewLayout {
        columns,
        width,
        zoom: 1.0,
    }
}

/// Adds columns until every card shows, and stops where the cards would get too small.
#[must_use]
pub fn fit_layout(view: OverviewSize, card_count: usize, card_height: f64) -> OverviewLayout {
    let shows = |layout: &OverviewLayout| {
        let rows = count(card_count.div_ceil(layout.columns));
        let height = rows * card_height + (rows - 1.0) * CARD_GAP;
        height * layout.zoom <= view.height - OVERVIEW_EDGE - room_under(card_count, layout.columns)
    };
    let mut layout = full_size_layout(view.width);
    while !shows(&layout) {
        let columns = layout.columns + 1;
        let width = count(columns) * CARD_WIDTH + (count(columns) - 1.0) * CARD_GAP;
        let zoom = (view.width - OVERVIEW_EDGE * 2.0) / width;
        if zoom < MIN_OVERVIEW_FIT_ZOOM {
            break;
        }
        layout = OverviewLayout {
            columns,
            width,
            zoom,
        };
    }
    layout
}

fn held_axis(offset: f64, size: f64, view_size: f64, room_after: f64, resting: f64) -> f64 {
    let end = view_size - room_after - size;
    if end >= OVERVIEW_EDGE - 0.5 {
        return resting;
    }
    OVERVIEW_EDGE.min(end.max(offset))
}

/// Holds the cards in the view: still while they fit, else stopped at their own edges.
#[must_use]
pub fn held_overview(
    place: &ViewerViewState,
    cards: OverviewSize,
    view: OverviewSize,
    under: f64,
) -> ViewerViewState {
    let zoom = place.zoom.get();
    let width = cards.width * zoom;
    let centered = js::round((view.width - width) / 2.0);
    ViewerViewState {
        x: Number::new(held_axis(
            place.x.get(),
            width,
            view.width,
            OVERVIEW_EDGE,
            centered,
        )),
        y: Number::new(held_axis(
            place.y.get(),
            cards.height * zoom,
            view.height,
            under,
            OVERVIEW_EDGE,
        )),
        zoom: place.zoom,
        fit: None,
    }
}

/// How far to move something so that it shows. What is too big shows its start.
#[must_use]
pub fn shift_into_view(start: f64, end: f64, from: f64, to: f64) -> f64 {
    if start < from || end - start > to - from {
        from - start
    } else if end > to {
        to - end
    } else {
        0.0
    }
}
