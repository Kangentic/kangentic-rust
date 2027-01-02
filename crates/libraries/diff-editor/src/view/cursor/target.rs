//! What is at a height of a text, and which character is nearest to the pointer. The parts of `mouseTarget.js` that need
//! no page.

use crate::ranges::Position;
use crate::view::draw::layout::PlacedZone;
use crate::view::pane::{Pane, ROW_HEIGHT};
use crate::view::scroll::whole;
use crate::view::text::wrap::as_float;

/// The rows a zone stands between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtZone {
    pub id: usize,
    pub before: Option<Position>,
    pub after: Option<Position>,
    /// The nearer of the two.
    pub place: Position,
}

impl AtZone {
    /// Past a zone it goes on in the direction the selection was started from: `_helpPositionJumpOverViewZone`.
    #[must_use]
    pub fn past(&self, anchor: Position) -> Option<Position> {
        let (before, after) = (self.before?, self.after?);
        Some(if before < anchor { before } else { after })
    }

    /// The line of the text above it, or 0 when it stands above the first one.
    #[must_use]
    pub fn line_above(&self, pane: &Pane) -> usize {
        self.before.map_or(0, |row| {
            let start = Position::new(row.line, 1);
            pane.rows().to_text(pane.text(), start).line
        })
    }
}

/// A height as whole pixels. All places in a layout are whole, so nothing is lost.
#[must_use]
pub fn from_top(height: f64) -> usize {
    usize::try_from(whole(height.floor())).unwrap_or(0)
}

/// `getZoneAtCoord`
#[must_use]
pub fn zone_at(pane: &Pane, height: f64) -> Option<AtZone> {
    let PlacedZone { zone, top } = pane.layout().zone_at(from_top(height))?;
    let after = (zone.after != pane.rows().count()).then(|| Position::new(zone.after + 1, 1));
    let before = (zone.after > 0).then(|| end_of_row(pane, zone.after));
    let is_upper_half = height < as_float(top) + as_float(zone.height) / 2.0;
    let place = if is_upper_half {
        before.or(after)
    } else {
        after.or(before)
    };
    Some(AtZone {
        id: zone.id,
        before,
        after,
        place: place?,
    })
}

#[must_use]
pub fn end_of_row(pane: &Pane, row: usize) -> Position {
    Position::new(row, pane.rows().last_column(pane.text(), row))
}

/// A column, and the two ends of the character it was found at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nearest {
    pub column: usize,
    pub from: usize,
    pub to: usize,
}

/// Of the characters around a column of a row, the end that is nearest to the pointer. `last` is the last column of the
/// row, and `left` measures where one is: `createMouseTargetFromHitTestPosition`.
#[must_use]
pub fn nearest(
    across: f64,
    column: usize,
    last: usize,
    mut left: impl FnMut(usize) -> Option<f64>,
) -> Option<Nearest> {
    let alone = Nearest {
        column,
        from: column,
        to: column,
    };
    let own = left(column)?;
    if (across - own).abs() < 1.0 {
        return Some(alone);
    }
    let mut points = vec![(own, column)];
    let beside = [column.checked_sub(1), column.checked_add(1)];
    for near in beside.into_iter().flatten() {
        if (1..=last).contains(&near) {
            points.extend(left(near).map(|left| (left, near)));
        }
    }
    points.sort_by(|one, other| one.0.total_cmp(&other.0));
    let around = points
        .windows(2)
        .find(|pair| (pair[0].0..=pair[1].0).contains(&across));
    Some(around.map_or(alone, |pair| {
        let is_first = (pair[0].0 - across).abs() < (pair[1].0 - across).abs();
        let (first, last) = (pair[0].1, pair[1].1);
        Nearest {
            column: if is_first { first } else { last },
            from: first.min(last),
            to: first.max(last),
        }
    }))
}

/// Where in the window to ask for the character of a row, when the pointer is `down` in the window and `height` in the
/// text. It is possible to press between two rows, so the middle of the row counts, or the edge of the view, which is
/// from `view.0` on and `view.1` high.
#[must_use]
pub fn down_in_row(down: f64, height: f64, row_top: usize, view: (f64, f64)) -> f64 {
    let middle = down + as_float(row_top) + as_float(ROW_HEIGHT / 2) - height;
    let (top, bottom) = (view.0, view.0 + view.1);
    if middle <= top {
        top + 1.0
    } else if middle >= bottom {
        bottom - 1.0
    } else {
        middle
    }
}
