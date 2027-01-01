//! Which rows of a long table are drawn: [`MeasuredRows`] with rows that are known by their place.

use std::borrow::Cow;
use std::ops::{Deref, DerefMut};

use kangentic_virtual_list::measured_rows::{MeasuredRows, Rows};

pub use kangentic_virtual_list::measured_rows::Scroller;

const ESTIMATED_ROW_HEIGHT: f64 = 45.0;

/// The rows to draw, and the height that stands for the others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub first: usize,
    pub last: usize,
    pub before: f64,
    pub after: f64,
}

/// So many rows. A height stays with the place of a row when the table is sorted, as in the original.
#[derive(Debug, Clone, Copy, Default)]
pub struct Places(usize);

impl Rows for Places {
    type Key = usize;
    const OVERSCAN: usize = 10;
    const DRAWS_FOR_SCROLL: bool = true;

    fn count(&self) -> usize {
        self.0
    }

    fn key(&self, index: usize) -> Cow<'_, usize> {
        Cow::Owned(index)
    }

    fn estimated_height(&self, _index: usize) -> f64 {
        ESTIMATED_ROW_HEIGHT
    }

    fn is_same(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

#[derive(Debug, Clone, Default)]
pub struct VirtualRows(MeasuredRows<Places>);

impl Deref for VirtualRows {
    type Target = MeasuredRows<Places>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for VirtualRows {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl VirtualRows {
    /// The rows to draw now, of a table with this many.
    pub fn draw(&mut self, count: usize) -> Option<Shown> {
        let drawn = self.0.draw(Places(count))?;
        let end = self.0.total_size();
        Some(Shown {
            first: drawn.first,
            last: drawn.last,
            before: self.0.start(drawn.first),
            after: end - self.0.start(drawn.last + 1),
        })
    }
}
