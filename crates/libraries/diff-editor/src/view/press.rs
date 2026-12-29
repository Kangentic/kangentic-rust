//! Presses of the mouse that follow one another, and how fast a text scrolls while the mouse is held outside of it.
//! Parts of `mouseHandler.js` and `dragScrolling.js`.

use super::layout::VisibleRows;
use super::pane::ROW_HEIGHT;
use super::wrap::as_float;
use crate::ranges::Position;

/// Two presses further apart than this are not one double click, in milliseconds.
const TOGETHER: f64 = 400.0;

/// Counts the presses at one place: `MouseDownState.trySetCount`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Presses {
    count: usize,
    place: Option<Position>,
    at_place: usize,
    time: f64,
}

impl Presses {
    /// The how many-th press this is. `counted` is what the browser says, and `now` is in milliseconds.
    pub fn next(&mut self, counted: usize, place: Position, now: f64) -> usize {
        let counted = if now - self.time > TOGETHER {
            1
        } else {
            counted
        };
        self.time = now;
        self.at_place = if self.place == Some(place) {
            self.at_place + 1
        } else {
            1
        };
        self.place = Some(place);
        self.count = counted.min(self.count + 1).min(self.at_place);
        self.count
    }
}

/// How many rows or characters to scroll in a second. `distance` is how far outside the mouse is, and `view` how much is
/// in view, both counted in the same: `_getScrollSpeed`.
#[must_use]
pub fn speed_outside(distance: f64, view: f64) -> f64 {
    if distance <= 1.5 {
        (view * (1.0 + distance)).max(30.0)
    } else if distance <= 3.0 {
        (view * (2.0 + distance)).max(60.0)
    } else {
        (view * (7.0 + distance)).max(200.0)
    }
}

/// On which side of the text the mouse is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Above,
    Below,
    Left,
    Right,
}

/// Where a text is, and the pointer: down the window, and across from the left edge of the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub down: f64,
    pub across: f64,
    pub top: f64,
    pub height: f64,
    /// Where the characters start and end across.
    pub left: f64,
    pub right: f64,
}

impl Room {
    /// On which side the pointer is outside, and how far. Above and below come first.
    #[must_use]
    pub fn outside(&self) -> Option<(Edge, f64)> {
        let bottom = self.top + self.height;
        if self.down < self.top {
            Some((Edge::Above, self.top - self.down))
        } else if self.down > bottom {
            Some((Edge::Below, self.down - bottom))
        } else if self.across <= self.left {
            Some((Edge::Left, self.left - self.across))
        } else if self.across >= self.right {
            Some((Edge::Right, self.across - self.right))
        } else {
            None
        }
    }
}

impl Edge {
    #[must_use]
    pub fn is_upright(self) -> bool {
        matches!(self, Self::Above | Self::Below)
    }

    /// How far to scroll after so many seconds outside. Rows count above and below, and characters beside the text.
    /// `view` is how high and how wide what is seen of the text is, and `character` the width of one:
    /// `_execute` of the two operations.
    #[must_use]
    pub fn moved(self, distance: f64, seconds: f64, view: (f64, f64), character: f64) -> f64 {
        let speed = |unit: f64, view: f64| speed_outside(distance / unit, view / unit) * unit;
        match self {
            Self::Above => -speed(as_float(ROW_HEIGHT), view.0) * seconds,
            Self::Below => speed(as_float(ROW_HEIGHT), view.0) * seconds,
            Self::Left => -speed(character, view.1) * seconds * 0.5,
            Self::Right => speed(character, view.1) * seconds * 0.5,
        }
    }

    /// The row at the upper or the lower edge that a selection goes on to, and whether it goes to the very end of the
    /// text. `count` is how many rows there are.
    #[must_use]
    pub fn row(self, view: &VisibleRows, count: usize) -> (usize, bool) {
        if self == Self::Above {
            (view.first, view.first == 1)
        } else {
            (view.last, view.last == count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_presses_at_one_place_that_come_soon_after_each_other() {
        let mut presses = Presses::default();
        let (here, there) = (Position::new(1, 1), Position::new(1, 2));
        assert_eq!(presses.next(1, here, 1000.0), 1);
        assert_eq!(presses.next(2, here, 1200.0), 2);
        assert_eq!(presses.next(3, here, 1400.0), 3);
        // The mouse moved a little, which the browser still counts.
        assert_eq!(presses.next(4, there, 1500.0), 1);
        assert_eq!(presses.next(5, there, 1600.0), 2);
        assert_eq!(presses.next(6, there, 2001.0), 1);
    }

    #[test]
    fn says_on_which_side_of_the_text_the_mouse_is() {
        let at = |across: f64, down: f64| {
            let room = Room {
                down,
                across,
                top: 40.0,
                height: 500.0,
                left: 50.0,
                right: 400.0,
            };
            room.outside().map(|(edge, far)| format!("{edge:?} {far}"))
        };
        let all = [
            ((60.0, 39.0), Some("Above 1")),
            ((10.0, 30.0), Some("Above 10")),
            ((60.0, 40.0), None),
            ((60.0, 540.0), None),
            ((60.0, 541.0), Some("Below 1")),
            ((900.0, 560.0), Some("Below 20")),
            ((50.0, 60.0), Some("Left 0")),
            ((51.0, 60.0), None),
            ((-10.0, 60.0), Some("Left 60")),
            ((399.0, 60.0), None),
            ((400.0, 60.0), Some("Right 0")),
            ((420.0, 60.0), Some("Right 20")),
        ];
        for ((across, down), expected) in all {
            assert_eq!(at(across, down).as_deref(), expected, "{across} {down}");
        }
    }

    #[test]
    fn scrolls_by_rows_up_and_down_and_half_as_fast_by_characters_across() {
        // 30 rows and 50 characters are seen, and the mouse is one of each outside.
        let moved = |edge: Edge, distance: f64, seconds: f64| {
            let far = edge.moved(distance, seconds, (540.0, 400.0), 8.0);
            format!("{far:.3}")
        };
        assert_eq!(moved(Edge::Below, 18.0, 1.0), "1080.000");
        assert_eq!(moved(Edge::Above, 18.0, 1.0), "-1080.000");
        assert_eq!(moved(Edge::Above, 18.0, 0.25), "-270.000");
        assert_eq!(moved(Edge::Right, 8.0, 1.0), "400.000");
        assert_eq!(moved(Edge::Left, 8.0, 0.5), "-200.000");
        assert_eq!(moved(Edge::Below, 36.0, 1.0), "2160.000");
    }

    #[test]
    fn goes_on_to_the_edge_of_the_view_or_to_the_end_of_the_text() {
        let view = |first, last| VisibleRows {
            first,
            last,
            shift: 0,
            tops: Vec::new(),
            middle: first,
            first_whole: first,
            last_whole: last,
        };
        let rows =
            |edge: Edge| [view(1, 30), view(2, 31), view(71, 100)].map(|view| edge.row(&view, 100));
        assert_eq!(rows(Edge::Above), [(1, true), (2, false), (71, false)]);
        assert_eq!(rows(Edge::Below), [(30, false), (31, false), (100, true)]);
    }
}
