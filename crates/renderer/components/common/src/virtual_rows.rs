//! Which rows of a long table are drawn, and where the table is scrolled to when a row turns out to have
//! another height than was thought.
//!
//! This is what the table uses of `@tanstack/virtual-core` 3.22: one column of rows, known by their place,
//! in an element that scrolls. Left out is what only another browser engine needs, and scrolling to a row.

use std::collections::{HashMap, HashSet};

const ESTIMATED_ROW_HEIGHT: f64 = 45.0;
/// Rows drawn above and below the ones in view.
const OVERSCAN: usize = 10;

/// The element the table scrolls in.
pub trait Scroller {
    /// `scrollHeight - clientHeight`
    fn max_offset(&self) -> f64;
    fn scroll_to(&self, offset: f64);
}

/// The rows to draw, and the height that stands for the others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub first: usize,
    pub last: usize,
    pub before: f64,
    pub after: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollDirection {
    Forward,
    Backward,
}

/// A scroll that went less far than it was meant to, because the page was not as high yet.
#[derive(Debug, Clone, Copy)]
struct Clamped {
    target: f64,
    max_at_write: f64,
}

#[derive(Debug, Clone)]
pub struct VirtualRows {
    count: usize,
    /// The measured heights. They stay with the place of a row when the table is sorted, as in the original.
    sizes: HashMap<usize, f64>,
    /// Where each row starts, and at the end where the last one ends.
    starts: Vec<f64>,
    /// By how much rows changed since `starts` was made.
    pending: Vec<(usize, f64)>,
    /// Rows that are in the page again and were not measured since.
    remounted: HashSet<usize>,
    /// The height of the element. Zero until it is in the page.
    outer: f64,
    offset: f64,
    is_scrolling: bool,
    direction: Option<ScrollDirection>,
    /// What the element scrolls beyond the rows, such as the head of the table.
    trailing: f64,
    /// Where the rows ended when they were last drawn.
    drawn_end: f64,
    /// Whether it scrolled, and the first and the last row in view, when someone was last told.
    noted: (bool, Option<(usize, usize)>),
    /// Where it scrolled to itself, until the page says so.
    pending_write: Option<f64>,
    clamped: Option<Clamped>,
}

impl Default for VirtualRows {
    fn default() -> Self {
        Self {
            count: 0,
            sizes: HashMap::new(),
            starts: vec![0.0],
            pending: Vec::new(),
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

impl VirtualRows {
    fn size(&self, index: usize) -> f64 {
        self.sizes
            .get(&index)
            .copied()
            .unwrap_or(ESTIMATED_ROW_HEIGHT)
    }

    fn lay_out(&mut self) {
        if self.pending.is_empty() && self.starts.len() == self.count + 1 {
            return;
        }
        self.pending.clear();
        let mut end = 0.0;
        self.starts = vec![0.0];
        for index in 0..self.count {
            end += self.size(index);
            self.starts.push(end);
        }
    }

    fn start(&self, index: usize) -> f64 {
        self.starts.get(index).copied().unwrap_or_default()
    }

    fn total(&mut self) -> f64 {
        self.lay_out();
        self.start(self.count)
    }

    /// The first and the last row in view.
    fn in_view(&mut self) -> Option<(usize, usize)> {
        let total = self.total();
        if self.count == 0 || self.outer == 0.0 {
            return None;
        }
        let last = self.count - 1;
        if last == 0 {
            return Some((0, 0));
        }
        let max_offset = (total + self.trailing - self.outer).max(0.0);
        let offset = self.offset.min(max_offset);
        let rows = self.starts.get(..self.count).unwrap_or_default();
        let first = match rows.binary_search_by(|start| start.total_cmp(&offset)) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };
        let mut end = first;
        while end < last && self.start(end + 1) < offset + self.outer {
            end += 1;
        }
        Some((first, end))
    }

    /// Whether other rows are in view than when this was last asked, or drawn. A scroll that starts or rests counts
    /// too, and the drawing that follows scrolls the rest of the way when the page has become higher.
    fn note(&mut self) -> bool {
        let now = (self.is_scrolling, self.in_view());
        let is_new = now != self.noted;
        self.noted = now;
        is_new
    }

    /// The rows to draw now, of a table with this many.
    pub fn draw(&mut self, count: usize) -> Option<Shown> {
        self.count = count;
        let in_view = self.in_view();
        self.noted = (self.is_scrolling, in_view);
        let (first, last) = in_view?;
        let first = first.saturating_sub(OVERSCAN);
        let last = (last + OVERSCAN).min(count - 1);
        self.drawn_end = self.total();
        Some(Shown {
            first,
            last,
            before: self.start(first),
            after: self.drawn_end - self.start(last + 1),
        })
    }

    /// The element is in the page. Like every method below that answers, it says whether to draw again.
    pub fn attach(&mut self, outer: f64, scroller: &impl Scroller) -> bool {
        self.outer = outer;
        self.write(self.offset, scroller);
        self.read_trailing(scroller);
        self.note()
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
        // The page rounds what was asked of it.
        let asked = self.pending_write.take();
        let offset = asked
            .filter(|asked| (offset - asked).abs() < 1.5)
            .unwrap_or(offset);
        self.clamped = self
            .clamped
            .filter(|clamped| (offset - clamped.max_at_write).abs() < 1.5);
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

    /// A row is in the page. While the user scrolls it waits for [`VirtualRows::measured`].
    pub fn mounted(&mut self, index: usize, height: f64, scroller: &impl Scroller) -> bool {
        if index >= self.count {
            return false;
        }
        let known = self.sizes.get(&index).copied();
        if known.is_some() {
            self.remounted.insert(index);
        }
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
            if *index < self.count {
                let is_remounted = self.remounted.remove(index);
                let (changed, scrolled) =
                    self.resize(*index, *height, is_remounted, has_scrolled, scroller);
                is_changed |= changed;
                has_scrolled |= scrolled;
            }
        }
        if is_changed {
            self.retry_clamped(scroller);
        }
        is_changed
    }

    /// Takes the height of a row. A row above the view that is higher than thought would push the view down,
    /// so the table scrolls along. The answer is whether the height is new, and whether it scrolled.
    fn resize(
        &mut self,
        index: usize,
        height: f64,
        is_remounted: bool,
        has_scrolled: bool,
        scroller: &impl Scroller,
    ) -> (bool, bool) {
        if self.starts.len() != self.count + 1 {
            self.lay_out();
        }
        let known = self.size(index);
        let change = height - known;
        if change == 0.0 {
            self.sizes.entry(index).or_insert(height);
            return (false, false);
        }
        // As in the original, rows before it count with their new height only once the table has scrolled.
        let moved = self
            .pending
            .iter()
            .filter(|(row, _)| has_scrolled && *row < index);
        let start = self.start(index) + moved.map(|(_, change)| change).sum::<f64>();
        let is_above = if is_remounted || !self.sizes.contains_key(&index) {
            start < self.offset
        } else {
            start + known <= self.offset && self.direction != Some(ScrollDirection::Backward)
        };
        self.sizes.insert(index, height);
        self.pending.push((index, change));
        if is_above {
            let target = self.offset + change;
            self.clamped = Self::clamped_by(target, scroller);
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

    fn clamped_by(target: f64, scroller: &impl Scroller) -> Option<Clamped> {
        let max_at_write = scroller.max_offset();
        (target > max_at_write + 0.5).then_some(Clamped {
            target,
            max_at_write,
        })
    }

    /// Scrolls the rest of the way once the page is higher. The answer is whether it did.
    fn retry_clamped(&mut self, scroller: &impl Scroller) -> bool {
        let max = scroller.max_offset();
        let Some(clamped) = self
            .clamped
            .filter(|clamped| max > clamped.max_at_write + 0.5)
        else {
            return false;
        };
        self.clamped = Self::clamped_by(clamped.target, scroller);
        self.write(clamped.target, scroller);
        true
    }

    /// The rows of the last [`VirtualRows::draw`] are in the page.
    pub fn drawn(&mut self, scroller: &impl Scroller) -> bool {
        if self.retry_clamped(scroller) {
            return false;
        }
        let target = self.clamped.map_or(self.offset, |clamped| clamped.target);
        let total = self.total();
        #[expect(clippy::float_cmp, reason = "the same sum when nothing changed since")]
        let is_unscrollable =
            total <= self.outer && self.drawn_end == total && scroller.max_offset() <= 0.5;
        if (self.clamped.is_none() && target <= 0.0) || !is_unscrollable {
            return false;
        }
        self.clamped = None;
        if self
            .pending_write
            .is_some_and(|asked| (asked - target).abs() < 1.01)
        {
            self.pending_write = Some(0.0);
        }
        let has_moved = self.offset > 0.0;
        self.offset = 0.0;
        has_moved
    }
}
