//! Which rows stay in the page while the list scrolls.
//!
//! The original draws again for each row that comes into view or leaves it, and each drawing costs a frame of a
//! fast screen. Here several rows come and go together, before anybody can see them, and the drawing after the
//! scroll has the rows of the original again.

use crate::virtual_list::{DrawnRows, OVERSCAN};

/// The library takes the list to rest after this long without a scroll.
pub const SCROLL_RESTS_AFTER_MS: i32 = 150;
/// With fewer rows than this beyond the view, more are drawn.
const FEW: usize = 4;
/// So many are drawn beyond the view then.
const MANY: usize = OVERSCAN + 4;
/// A drawing leaves out rows the reader scrolled away from once they are this far off. The next drawing comes some
/// `MANY - FEW` rows later, so until then there are up to 40, and near an end of
/// the list, where no more rows can come, a few more.
const LEFT_BEHIND: usize = 32;

/// When the rows for a new place of the view have to be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextDrawing {
    NotYet,
    /// Nobody sees a missing row yet, so it can wait until the frame is out.
    AfterFrame,
    Now,
}

fn has_around(drawn: DrawnRows, in_view: DrawnRows, beyond: usize, last_row: usize) -> bool {
    drawn.first <= in_view.first.saturating_sub(beyond)
        && drawn.last >= (in_view.last + beyond).min(last_row)
}

#[must_use]
pub fn next_drawing(
    drawn: Option<DrawnRows>,
    in_view: Option<DrawnRows>,
    last_row: usize,
) -> NextDrawing {
    let Some((drawn, in_view)) = drawn.zip(in_view) else {
        return NextDrawing::Now;
    };
    if has_around(drawn, in_view, FEW, last_row) {
        NextDrawing::NotYet
    } else if has_around(drawn, in_view, 1, last_row) {
        NextDrawing::AfterFrame
    } else {
        NextDrawing::Now
    }
}

/// The rows to draw in the middle of a scroll, when `drawn` are in the page.
#[must_use]
pub fn rows_while_scrolling(drawn: DrawnRows, in_view: DrawnRows, last_row: usize) -> DrawnRows {
    let around = |beyond: usize| DrawnRows {
        first: in_view.first.saturating_sub(beyond),
        last: (in_view.last + beyond).min(last_row),
    };
    let (few, many, behind) = (around(FEW), around(MANY), around(LEFT_BEHIND));
    if drawn.last < in_view.first || drawn.first > in_view.last {
        // A jump. Nothing that is in the page is of use.
        return around(OVERSCAN);
    }
    if has_around(drawn, in_view, FEW, last_row) {
        return drawn;
    }
    DrawnRows {
        first: if drawn.first > few.first {
            many.first
        } else {
            drawn.first.max(behind.first)
        },
        last: if drawn.last < few.last {
            many.last
        } else {
            drawn.last.min(behind.last)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAST_ROW: usize = 200;

    fn view(first: usize) -> DrawnRows {
        DrawnRows {
            first,
            last: (first + 5).min(LAST_ROW),
        }
    }

    /// Scrolls over these places and counts the drawings.
    fn drawings(places: impl Iterator<Item = usize>, mut drawn: DrawnRows) -> usize {
        let mut count = 0;
        for first in places {
            let in_view = view(first);
            if next_drawing(Some(drawn), Some(in_view), LAST_ROW) != NextDrawing::NotYet {
                drawn = rows_while_scrolling(drawn, in_view, LAST_ROW);
                count += 1;
            }
            assert!(
                has_around(drawn, in_view, FEW, LAST_ROW),
                "{drawn:?} for {in_view:?}"
            );
            assert!(drawn.last <= LAST_ROW);
            let left_behind = in_view.first.saturating_sub(drawn.first);
            let left_behind = left_behind.max(drawn.last.saturating_sub(in_view.last));
            assert!(
                left_behind <= LEFT_BEHIND + MANY,
                "{drawn:?} for {in_view:?}"
            );
        }
        count
    }

    #[test]
    fn has_every_row_in_view_on_the_way_up_and_down() {
        let at_end = DrawnRows {
            first: 187,
            last: 200,
        };
        assert!(drawings((0..=195).rev(), at_end) <= 195 / 8 + 1);
        let at_start = DrawnRows { first: 0, last: 13 };
        assert!(drawings(0..=195, at_start) <= 195 / 8 + 1);
        for step in [2, 7, 30, 90] {
            drawings((0..=195).rev().step_by(step), at_end);
            drawings((0..=195).step_by(step), at_start);
        }
    }

    #[test]
    fn a_jump_draws_what_the_original_draws() {
        let drawn = DrawnRows {
            first: 187,
            last: 200,
        };
        let expected = DrawnRows {
            first: 42,
            last: 63,
        };
        assert_eq!(
            next_drawing(Some(drawn), Some(view(50)), LAST_ROW),
            NextDrawing::Now
        );
        assert_eq!(rows_while_scrolling(drawn, view(50), LAST_ROW), expected);
    }

    #[test]
    fn keeps_the_rows_while_there_are_enough() {
        let drawn = DrawnRows {
            first: 42,
            last: 63,
        };
        for first in 46..=54 {
            assert_eq!(rows_while_scrolling(drawn, view(first), LAST_ROW), drawn);
        }
        let more = DrawnRows {
            first: 33,
            last: 63,
        };
        assert_eq!(rows_while_scrolling(drawn, view(45), LAST_ROW), more);
    }

    /// What is in the page and still in view is not made a second time, however little it is.
    #[test]
    fn one_row_that_is_still_in_view_is_no_jump() {
        let drawn = DrawnRows {
            first: 30,
            last: 50,
        };
        let expected = DrawnRows {
            first: 30,
            last: 67,
        };
        assert_eq!(rows_while_scrolling(drawn, view(50), LAST_ROW), expected);
        let drawn = DrawnRows {
            first: 55,
            last: 75,
        };
        let expected = DrawnRows {
            first: 38,
            last: 75,
        };
        assert_eq!(rows_while_scrolling(drawn, view(50), LAST_ROW), expected);
    }

    /// Only the side that runs out of rows gets new ones.
    #[test]
    fn a_side_that_has_enough_rows_stays_as_it_is() {
        let drawn = DrawnRows {
            first: 46,
            last: 58,
        };
        let expected = DrawnRows {
            first: 46,
            last: 67,
        };
        assert_eq!(rows_while_scrolling(drawn, view(50), LAST_ROW), expected);
        let drawn = DrawnRows {
            first: 47,
            last: 59,
        };
        let expected = DrawnRows {
            first: 38,
            last: 59,
        };
        assert_eq!(rows_while_scrolling(drawn, view(50), LAST_ROW), expected);
    }

    #[test]
    fn waits_for_the_frame_only_while_nothing_is_missing() {
        let drawn = DrawnRows {
            first: 42,
            last: 63,
        };
        let next = |first| next_drawing(Some(drawn), Some(view(first)), LAST_ROW);
        assert_eq!(next(46), NextDrawing::NotYet);
        assert_eq!(next(45), NextDrawing::AfterFrame);
        assert_eq!(next(43), NextDrawing::AfterFrame);
        assert_eq!(next(42), NextDrawing::Now);
        assert_eq!(next(59), NextDrawing::Now);
        assert_eq!(
            next_drawing(None, Some(view(3)), LAST_ROW),
            NextDrawing::Now
        );
    }
}
