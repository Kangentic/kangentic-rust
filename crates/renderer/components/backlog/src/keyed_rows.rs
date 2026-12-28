//! Which rows of a long list are drawn: [`MeasuredRows`] with rows that are known by their ids, so a height goes with
//! its row when a filter leaves other rows out.

use std::borrow::Cow;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use kangentic_virtual_list::measured_rows::{MeasuredRows, Rows};

const ESTIMATED_ROW_HEIGHT: f64 = 64.0;

/// A row to draw, and how far from the top of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedRow {
    pub index: usize,
    pub start: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Ids(Vec<Rc<str>>);

impl Rows for Ids {
    type Key = Rc<str>;
    const OVERSCAN: usize = 10;
    const DRAWS_FOR_SCROLL: bool = true;

    fn count(&self) -> usize {
        self.0.len()
    }

    fn key(&self, index: usize) -> Cow<'_, Rc<str>> {
        Cow::Borrowed(&self.0[index])
    }

    fn estimated_height(&self, _index: usize) -> f64 {
        ESTIMATED_ROW_HEIGHT
    }
}

#[derive(Debug, Clone, Default)]
pub struct KeyedRows(MeasuredRows<Ids>);

impl Deref for KeyedRows {
    type Target = MeasuredRows<Ids>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for KeyedRows {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl KeyedRows {
    /// The rows to draw now, of a list with these ids.
    pub fn draw(&mut self, ids: Vec<Rc<str>>) -> Vec<PlacedRow> {
        let Some(drawn) = self.0.draw(Ids(ids)) else {
            return Vec::new();
        };
        let placed = |index| PlacedRow {
            index,
            start: self.0.start(index),
        };
        (drawn.first..=drawn.last).map(placed).collect()
    }

    /// How high the whole list is. Only a list that is shown asks this.
    pub fn total(&mut self) -> f64 {
        self.0.total_size()
    }
}
