//! Which rows of a long list are drawn, and where the list is scrolled to when a row turns out to have another
//! height than was thought.
//!
//! This is what a table, a dialog and the monitor use of `@tanstack/virtual-core` 3.22: one column of rows in an
//! element that scrolls. Left out is what only another browser engine needs, and scrolling to a row. The list of
//! [`virtual_list`](crate::virtual_list) has both.
//!
//! Nothing in here touches the page.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::clamped::{Clamped, is_about, is_read_back};
use crate::layout::Layout;
use crate::virtual_list::DrawnRows;

/// The element the rows scroll in.
pub trait Scroller {
    /// `scrollHeight - clientHeight`
    fn max_offset(&self) -> f64;
    fn scroll_to(&self, offset: f64);
    /// The height of a row is no number, so nobody knows which rows are in view. It can come at every drawing.
    fn height_unknown(&self) {}
}

/// The rows of one drawing, and what every list of this kind has.
pub trait Rows: Default {
    /// What a measured height belongs to: the place of a row, or its id, so that the height goes with it.
    type Key: Clone + Eq + Hash;
    /// Rows drawn above and below the ones in view.
    const OVERSCAN: usize;
    /// Whether the list is drawn again when a scroll starts or rests, also with the same rows in view.
    const DRAWS_FOR_SCROLL: bool;

    fn count(&self) -> usize;
    fn key(&self, index: usize) -> Cow<'_, Self::Key>;
    /// What a row counts as until it was in the page once.
    fn estimated_height(&self, index: usize) -> f64;
    /// Whether each row is the same one as in `other`.
    fn is_same(&self, _other: &Self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollDirection {
    Forward,
    Backward,
}

#[derive(Debug, Clone)]
pub struct MeasuredRows<List: Rows> {
    rows: List,
    /// The measured heights. One stays when its row is left out for a while.
    sizes: HashMap<List::Key, f64>,
    layout: Layout,
    /// Rows that are in the page again and were not measured since.
    remounted: HashSet<List::Key>,
    /// The height of the element. Zero until it is in the page.
    outer: f64,
    offset: f64,
    is_scrolling: bool,
    direction: Option<ScrollDirection>,
    /// What the element scrolls beyond the rows, such as the head of a table or a padding.
    trailing: f64,
    /// Where the rows ended when somebody last asked for the height of all.
    drawn_end: f64,
    /// Whether it scrolls and which rows are in view, when someone was last told.
    noted: (bool, Option<DrawnRows>),
    /// Where it scrolled to itself, until the page says so.
    pending_write: Option<f64>,
    clamped: Option<Clamped>,
}

impl<List: Rows> Default for MeasuredRows<List> {
    fn default() -> Self {
        Self {
            rows: List::default(),
            sizes: HashMap::new(),
            layout: Layout::default(),
            remounted: HashSet::new(),
            outer: 0.0,
            offset: 0.0,
            is_scrolling: false,
            direction: None,
            trailing: 0.0,
            drawn_end: f64::INFINITY,
            noted: (false, None),
            pending_write: None,
            clamped: None,
        }
    }
}

impl<List: Rows> MeasuredRows<List> {
    fn lay_out(&mut self) {
        let (rows, sizes) = (&self.rows, &self.sizes);
        self.layout.reckon(rows.count(), 0.0, |index| {
            let measured = sizes.get(&*rows.key(index)).copied();
            measured.unwrap_or_else(|| rows.estimated_height(index))
        });
    }

    fn end(&mut self) -> f64 {
        self.lay_out();
        self.layout.end().unwrap_or_default()
    }

    /// The first and the last row in view.
    fn in_view(&mut self) -> Option<DrawnRows> {
        let total = self.end();
        let last_row = self.rows.count().checked_sub(1)?;
        if self.outer == 0.0 {
            return None;
        }
        if last_row == 0 {
            return Some(DrawnRows { first: 0, last: 0 });
        }
        let max_offset = (total + self.trailing - self.outer).max(0.0);
        let offset = self.offset.min(max_offset);
        let first = self.layout.row_at(offset)?;
        let last = self.layout.last_above(first, offset + self.outer);
        Some(DrawnRows { first, last })
    }

    fn look(&mut self) -> (bool, Option<DrawnRows>) {
        (List::DRAWS_FOR_SCROLL && self.is_scrolling, self.in_view())
    }

    /// Whether there is something new since this was last asked, or drawn. With [`Rows::DRAWS_FOR_SCROLL`] a scroll
    /// that starts or rests counts too, and the drawing that follows scrolls the rest of the way when the page has
    /// become higher.
    fn note(&mut self) -> bool {
        let now = self.look();
        let is_new = now != self.noted;
        self.noted = now;
        is_new
    }

    /// The rows to draw now, of a list with these.
    pub fn draw(&mut self, rows: List) -> Option<DrawnRows> {
        if !self.rows.is_same(&rows) {
            self.layout.forget();
        }
        self.rows = rows;
        self.noted = self.look();
        let in_view = self.noted.1?;
        Some(DrawnRows {
            first: in_view.first.saturating_sub(List::OVERSCAN),
            last: (in_view.last + List::OVERSCAN).min(self.rows.count() - 1),
        })
    }

    /// Where a row starts, as of the last [`MeasuredRows::draw`]. For the place after the last row, where that ends.
    #[must_use]
    pub fn start(&self, index: usize) -> f64 {
        let start = self.layout.starts().get(index).copied();
        start.or_else(|| self.layout.end()).unwrap_or_default()
    }

    /// The height of all rows, drawn or not. Call it for each drawing that gives the element this height, and for no
    /// other: what the element scrolls beyond it is reckoned from it.
    pub fn total_size(&mut self) -> f64 {
        self.drawn_end = self.end();
        self.drawn_end
    }

    /// The element is in the page, at its top. Like every method below that answers, it says whether to draw again.
    pub fn attach(&mut self, outer: f64, scroller: &impl Scroller) -> bool {
        self.attach_at(outer, 0.0, scroller)
    }

    /// The element is in the page, scrolled to `offset`. A scroll of the element before it is over.
    pub fn attach_at(&mut self, outer: f64, offset: f64, scroller: &impl Scroller) -> bool {
        self.is_scrolling = false;
        self.direction = None;
        self.clamped = None;
        self.trailing = 0.0;
        self.offset = offset;
        self.outer = outer;
        // The library looks before it knows what the element scrolls beyond the rows, and again after.
        let is_new = self.note();
        self.write(offset, scroller);
        self.read_trailing(scroller);
        self.note() || is_new
    }

    /// The element has another height.
    pub fn resize_outer(&mut self, outer: f64) -> bool {
        self.outer = outer;
        self.note()
    }

    fn read_trailing(&mut self, scroller: &impl Scroller) {
        self.trailing = (scroller.max_offset() + self.outer - self.drawn_end).max(0.0);
    }

    /// The page says where the element is scrolled to: at each step, and once more when it rests.
    pub fn scrolled(&mut self, offset: f64, is_scrolling: bool, scroller: &impl Scroller) -> bool {
        #[expect(clippy::float_cmp, reason = "the same number as last time")]
        let is_same = offset == self.offset;
        if is_scrolling {
            self.read_trailing(scroller);
            if is_same && self.pending_write.is_none() {
                return false;
            }
        }
        let asked = self.pending_write.take();
        let offset = asked
            .filter(|asked| is_read_back(offset, *asked))
            .unwrap_or(offset);
        self.clamped = self
            .clamped
            .filter(|clamped| is_read_back(offset, clamped.max_at_write));
        self.direction = if !is_scrolling {
            None
        } else if self.offset < offset {
            Some(ScrollDirection::Forward)
        } else if self.offset > offset {
            Some(ScrollDirection::Backward)
        } else {
            self.direction
        };
        self.offset = offset;
        self.is_scrolling = is_scrolling;
        self.note()
    }

    /// A row is in the page. While the user scrolls it waits for [`MeasuredRows::measured`].
    pub fn mounted(&mut self, index: usize, height: f64, scroller: &impl Scroller) -> bool {
        if index >= self.rows.count() {
            return false;
        }
        let known = {
            let key = self.rows.key(index);
            let known = self.sizes.get(&*key).copied();
            if known.is_some() {
                self.remounted.insert(key.into_owned());
            }
            known
        };
        if self.is_scrolling {
            return false;
        }
        let is_changed = self
            .resize(index, known.unwrap_or(height), false, false, scroller)
            .0;
        if is_changed {
            self.retry_clamped(scroller);
        }
        is_changed
    }

    /// Rows were measured together.
    pub fn measured(&mut self, rows: &[(usize, f64)], scroller: &impl Scroller) -> bool {
        let (mut is_changed, mut has_scrolled) = (false, false);
        for (index, height) in rows {
            if *index >= self.rows.count() {
                continue;
            }
            let is_remounted = self.remounted.remove(&*self.rows.key(*index));
            let (changed, scrolled) =
                self.resize(*index, *height, is_remounted, has_scrolled, scroller);
            is_changed |= changed;
            has_scrolled |= scrolled;
        }
        if is_changed {
            self.retry_clamped(scroller);
        }
        is_changed
    }

    /// Takes the height of a row. A row above the view that is higher than thought would push the view down,
    /// so the list scrolls along. The answer is whether the height is new, and whether it scrolled.
    fn resize(
        &mut self,
        index: usize,
        height: f64,
        is_remounted: bool,
        has_scrolled: bool,
        scroller: &impl Scroller,
    ) -> (bool, bool) {
        let key = self.rows.key(index);
        let measured = self.sizes.get(&*key).copied();
        let known = measured.unwrap_or_else(|| self.rows.estimated_height(index));
        let change = height - known;
        if change == 0.0 {
            if measured.is_none() {
                self.sizes.insert(key.into_owned(), height);
            }
            return (false, false);
        }
        // As in the original, rows before it count with their new height only once the list has scrolled.
        let start = self.layout.start_now(index, has_scrolled);
        let is_above = if is_remounted || measured.is_none() {
            start < self.offset
        } else {
            start + known <= self.offset && self.direction != Some(ScrollDirection::Backward)
        };
        self.sizes.insert(key.into_owned(), height);
        self.layout.changed(index, change);
        if is_above {
            let target = self.offset + change;
            self.clamped = Clamped::by(target, scroller.max_offset());
            self.write(target, scroller);
            self.pending_write = Some(target.max(0.0));
            self.offset = target.max(0.0);
        }
        (true, is_above)
    }

    fn write(&mut self, target: f64, scroller: &impl Scroller) {
        self.pending_write = Some(target);
        scroller.scroll_to(target);
    }

    /// Scrolls the rest of the way once the page is higher. The answer is whether it did.
    fn retry_clamped(&mut self, scroller: &impl Scroller) -> bool {
        let max = scroller.max_offset();
        let Some(clamped) = self.clamped.filter(|clamped| clamped.can_go_on(max)) else {
            return false;
        };
        self.clamped = Clamped::by(clamped.target, max);
        self.write(clamped.target, scroller);
        true
    }

    /// The rows of the last [`MeasuredRows::draw`] are in the page.
    pub fn drawn(&mut self, scroller: &impl Scroller) -> bool {
        if self.layout.end().is_some_and(|end| !end.is_finite()) {
            scroller.height_unknown();
        }
        if self.retry_clamped(scroller) {
            return false;
        }
        let target = self.clamped.map_or(self.offset, |clamped| clamped.target);
        let total = self.end();
        #[expect(clippy::float_cmp, reason = "the same sum when nothing changed since")]
        let is_unscrollable =
            total <= self.outer && self.drawn_end == total && scroller.max_offset() <= 0.5;
        if (self.clamped.is_none() && target <= 0.0) || !is_unscrollable {
            return false;
        }
        self.clamped = None;
        if self
            .pending_write
            .is_some_and(|asked| is_about(asked, target))
        {
            self.pending_write = Some(0.0);
        }
        let has_moved = self.offset > 0.0;
        self.offset = 0.0;
        has_moved
    }
}
