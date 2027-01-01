//! Scrolling across to pieces of rows once they are drawn: `HorizontalRevealRequest` of `viewLines.js`.

use super::draw::layout::VisibleRows;
use super::draw::overlays::Measured;
use crate::ranges::Range;

/// Pieces of rows to scroll to once they are drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealAcross {
    pub pieces: Vec<Range>,
    pub by_mouse: bool,
    /// How far across it was when it was asked for. Scrolling to somewhere else ends it.
    pub across: i64,
    /// The heights it can be scrolled to meanwhile.
    pub down: (i64, i64),
}

/// What becomes of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Somebody scrolled elsewhere.
    Over,
    /// Not all of its rows are there yet.
    Waiting,
    Ready,
}

impl RevealAcross {
    #[must_use]
    pub fn stage(&self, (across, down): (i64, i64), view: &VisibleRows) -> Stage {
        if across != self.across || down < self.down.0 || down > self.down.1 {
            return Stage::Over;
        }
        let is_in_view =
            |range: &Range| view.first <= range.start.line && range.end.line <= view.last;
        if self.pieces.iter().all(is_in_view) {
            Stage::Ready
        } else {
            Stage::Waiting
        }
    }

    /// From where to where all of them go. Nothing when one is over several rows or cannot be measured.
    pub fn edges(
        &self,
        mut measure: impl FnMut(usize, usize, usize) -> Option<Measured>,
    ) -> Option<(f64, f64)> {
        let (mut left, mut right) = (f64::INFINITY, 0.0_f64);
        for Range { start, end } in &self.pieces {
            if start.line != end.line {
                return None;
            }
            for piece in &measure(start.line, start.column, end.column)?.pieces {
                left = left.min(piece.left.round());
                right = right.max((piece.left + piece.width).round());
            }
        }
        left.is_finite().then_some((left, right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ranges::Position;
    use crate::view::draw::overlays::Piece;

    fn reveal(pieces: &[(usize, usize, usize, usize)]) -> RevealAcross {
        let range = |&(line, column, to_line, to_column): &(usize, usize, usize, usize)| {
            Range::new(
                Position::new(line, column),
                Position::new(to_line, to_column),
            )
        };
        RevealAcross {
            pieces: pieces.iter().map(range).collect(),
            by_mouse: false,
            across: 30,
            down: (100, 200),
        }
    }

    fn view(first: usize, last: usize) -> VisibleRows {
        VisibleRows {
            first,
            last,
            shift: 0,
            tops: Vec::new(),
            middle: first,
            first_whole: first,
            last_whole: last,
        }
    }

    #[test]
    fn it_waits_for_its_rows_and_ends_when_somebody_scrolls_elsewhere() {
        let two = reveal(&[(5, 1, 5, 9), (12, 3, 12, 4)]);
        let all = view(5, 12);
        for (position, expected) in [
            ((30, 100), Stage::Ready),
            ((30, 200), Stage::Ready),
            ((30, 99), Stage::Over),
            ((30, 201), Stage::Over),
            ((31, 150), Stage::Over),
            ((29, 150), Stage::Over),
        ] {
            assert_eq!(two.stage(position, &all), expected, "{position:?}");
        }
        assert_eq!(two.stage((30, 150), &view(6, 12)), Stage::Waiting);
        assert_eq!(two.stage((30, 150), &view(5, 11)), Stage::Waiting);
    }

    #[test]
    fn its_edges_are_those_of_all_pieces_in_whole_pixels() {
        let measure = |row: usize, from: usize, to: usize| {
            let at = |column: usize| f64::from(u32::try_from(column).unwrap_or(0)) * 6.3;
            let piece = Piece {
                left: at(from),
                width: at(to) - at(from),
            };
            (row != 7).then(|| Measured {
                pieces: if row == 8 { Vec::new() } else { vec![piece] },
                is_past_end: false,
            })
        };
        let edges = |pieces: &[_]| {
            reveal(pieces)
                .edges(measure)
                .map(|edges| format!("{edges:?}"))
        };
        assert_eq!(edges(&[(5, 10, 5, 20)]).as_deref(), Some("(63.0, 126.0)"));
        assert_eq!(
            edges(&[(5, 10, 5, 20), (6, 2, 6, 5), (9, 15, 9, 21)]).as_deref(),
            Some("(13.0, 132.0)")
        );
        // Over two rows, in a row that cannot be measured, and one with nothing in it.
        assert_eq!(edges(&[(5, 1, 6, 2)]), None);
        assert_eq!(edges(&[(5, 1, 5, 2), (7, 1, 7, 2)]), None);
        assert_eq!(edges(&[(8, 1, 8, 1)]), None);
    }
}
