//! The size a terminal starts at.

use kangentic_shared_types::Number;

use crate::session_row::Grid;

/// `DEFAULT_PTY_COLS` and `DEFAULT_PTY_ROWS`
pub const DEFAULT_PTY_GRID: Grid = Grid {
    cols: 120,
    rows: 30,
};

pub(super) const MIN_COLS: u32 = 2;
pub(super) const MIN_ROWS: u32 = 1;

/// A side the caller asked for, as whole cells. One that is no finite number counts as not asked for.
pub(super) fn usable(side: Option<Number>, least: u32) -> Option<u32> {
    let side = side.map(Number::get).filter(|side| side.is_finite())?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast of a float stops at the ends of the range, and the least side is above zero"
    )]
    let whole = side.floor() as u32;
    Some(whole.max(least))
}

/// Each side comes from the first of these that has one: the size a window asked for while the session waited,
/// the size the caller asks for, the task's earlier terminal, the session's record.
pub(super) fn spawn_grid(
    pending: Option<Grid>,
    requested: (Option<u32>, Option<u32>),
    inherited: Option<Grid>,
    restored: Option<Grid>,
) -> Grid {
    let kept = inherited.or(restored).unwrap_or(DEFAULT_PTY_GRID);
    pending.unwrap_or(Grid {
        cols: requested.0.unwrap_or(kept.cols),
        rows: requested.1.unwrap_or(kept.rows),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Case (e3) of `session-spawn-flow.test.ts`. A recording cannot hold these numbers.
    #[test]
    fn a_side_that_is_no_number_was_not_asked_for() {
        for side in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(usable(Some(Number::new(side)), MIN_COLS), None);
        }
        assert_eq!(usable(Some(Number::new(-4.5)), MIN_ROWS), Some(1));
        assert_eq!(usable(None, MIN_COLS), None);
    }
}
