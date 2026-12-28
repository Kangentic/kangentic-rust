//! Places and ranges in a text, and what changed between two texts. Lines and columns count from 1, and a column
//! counts UTF-16 units, as in the original.

use std::cmp::{max, min};

/// A place between two characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Position {
    #[must_use]
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// From one place to a later one, the last not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

impl Range {
    /// The two places in either order.
    #[must_use]
    pub fn new(one: Position, other: Position) -> Self {
        Self {
            start: min(one, other),
            end: max(one, other),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Whether `position` is in it or at one of its ends.
    #[must_use]
    pub fn contains(&self, position: Position) -> bool {
        self.start <= position && position <= self.end
    }
}

/// Whole lines, the last not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineRange {
    pub start: usize,
    pub end: usize,
}

impl LineRange {
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    #[must_use]
    pub const fn contains(&self, line: usize) -> bool {
        self.start <= line && line < self.end
    }

    #[must_use]
    pub fn join(&self, other: &Self) -> Self {
        Self::new(min(self.start, other.start), max(self.end, other.end))
    }

    /// Empty when the two only touch, `None` when they do not even do that.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let (start, end) = (max(self.start, other.start), min(self.end, other.end));
        (start <= end).then_some(Self::new(start, end))
    }

    #[must_use]
    pub const fn of_length(start: usize, length: usize) -> Self {
        Self::new(start, start + length)
    }

    #[must_use]
    pub const fn intersects(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    #[must_use]
    pub const fn intersects_or_touches(&self, other: &Self) -> bool {
        self.start <= other.end && other.start <= self.end
    }
}

/// One replaced piece of text inside a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InnerChange {
    pub original: Range,
    pub modified: Range,
}

/// Lines of the original and the lines that took their place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub original: LineRange,
    pub modified: LineRange,
    /// `None` when the comparison did not look inside the lines.
    pub inner: Option<Vec<InnerChange>>,
}

/// What a comparison found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinesDiff {
    pub changes: Vec<Change>,
    /// The time ran out, so the changes are coarser than they could be.
    pub hit_timeout: bool,
}
