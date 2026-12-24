//! Which lines of the monitor are drawn and where, and where the list is scrolled to when a line turns out to have
//! another height than was thought.
//!
//! This is what the monitor uses of `@tanstack/virtual-core` 3.22: one column of lines in an element that scrolls. A
//! line is known by its key, so its height goes with it when the sessions are sorted anew. What only another browser
//! engine needs is left out, and so is scrolling to a line.

use std::collections::{HashMap, HashSet};

/// Lines drawn above and below the ones in view.
const OVERSCAN: usize = 6;

/// The element the list scrolls in.
pub(crate) trait Scroller {
    /// `scrollTop`
    fn offset(&self) -> f64;
    /// `clientHeight`
    fn outer(&self) -> f64;
    /// `scrollHeight - clientHeight`
    fn max_offset(&self) -> f64;
    fn scroll_to(&self, offset: f64);
}

/// A line, before anything about it is measured.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unit {
    pub key: String,
    /// What it counts as until it was in the page once.
    pub estimate: f64,
}

/// The lines to draw. `starts` has where each one is, from the `first` on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Shown {
    pub first: usize,
    pub starts: Vec<f64>,
    /// The height of all lines.
    pub total: f64,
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

#[derive(Debug, Default)]
pub(crate) struct UnitRows {
    units: Vec<Unit>,
    /// The measured heights, also of lines that are not in the list now.
    sizes: HashMap<String, f64>,
    /// Where each line starts, and at the end where the last one ends.
    starts: Vec<f64>,
    /// By how much lines changed since `starts` was made.
    pending: Vec<(usize, f64)>,
    /// Lines that are in the page again and were not measured since.
    remounted: HashSet<String>,
    /// The height of the element. Zero until it is in the page.
    outer: f64,
    offset: f64,
    is_scrolling: bool,
    direction: Option<ScrollDirection>,
    /// What the element scrolls beyond the lines: its padding.
    trailing: f64,
    /// Where the lines ended when they were last drawn. `None` before that.
    drawn_end: Option<f64>,
    /// The first and the last line in view when someone was last told.
    noted: Option<(usize, usize)>,
    /// Where it scrolled to itself, until the page says so.
    pending_write: Option<f64>,
    clamped: Option<Clamped>,
}

impl UnitRows {
    fn size(&self, index: usize) -> f64 {
        self.units.get(index).map_or(0.0, |unit| {
            self.sizes.get(&unit.key).copied().unwrap_or(unit.estimate)
        })
    }

    fn lay_out(&mut self) {
        self.pending.clear();
        let mut end = 0.0;
        self.starts = vec![0.0];
        for index in 0..self.units.len() {
            end += self.size(index);
            self.starts.push(end);
        }
    }

    fn start(&self, index: usize) -> f64 {
        self.starts.get(index).copied().unwrap_or_default()
    }

    fn total(&mut self) -> f64 {
        if !self.pending.is_empty() {
            self.lay_out();
        }
        self.start(self.units.len())
    }

    /// The first and the last line in view.
    fn in_view(&mut self) -> Option<(usize, usize)> {
        let total = self.total();
        let last = self.units.len().checked_sub(1)?;
        if self.outer == 0.0 {
            return None;
        }
        if last == 0 {
            return Some((0, 0));
        }
        let max_offset = (total + self.trailing - self.outer).max(0.0);
        let offset = self.offset.min(max_offset);
        let starts = self.starts.get(..=last).unwrap_or_default();
        let first = match starts.binary_search_by(|start| start.total_cmp(&offset)) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };
        let mut end = first;
        while end < last && self.start(end + 1) < offset + self.outer {
            end += 1;
        }
        Some((first, end))
    }

    /// Whether other lines are in view than when this was last asked, or drawn.
    fn note(&mut self) -> bool {
        let in_view = self.in_view();
        let is_new = in_view != self.noted;
        self.noted = in_view;
        is_new
    }

    /// The lines to draw now.
    pub fn draw(&mut self, units: Vec<Unit>) -> Shown {
        self.units = units;
        self.lay_out();
        self.noted = self.in_view();
        let total = self.total();
        self.drawn_end = Some(total);
        let Some((first, last)) = self.noted else {
            return Shown {
                total,
                ..Shown::default()
            };
        };
        let first = first.saturating_sub(OVERSCAN);
        let last = (last + OVERSCAN).min(self.units.len() - 1);
        Shown {
            first,
            starts: (first..=last).map(|index| self.start(index)).collect(),
            total,
        }
    }

    /// The element is in the page. Like every method below that answers, it says whether to draw again.
    pub fn attach(&mut self, scroller: &impl Scroller) -> bool {
        self.offset = scroller.offset();
        self.outer = scroller.outer();
        self.write(self.offset, scroller);
        self.read_trailing(scroller);
        self.note()
    }

    /// The element has another height.
    pub fn resize_outer(&mut self, scroller: &impl Scroller) -> bool {
        self.outer = scroller.outer();
        self.note()
    }

    fn read_trailing(&mut self, scroller: &impl Scroller) {
        let drawn_end = self.drawn_end.unwrap_or(f64::INFINITY);
        self.trailing = (scroller.max_offset() + self.outer - drawn_end).max(0.0);
    }

    /// The page says where the element is scrolled to: at each step, and once more when it rests.
    pub fn scrolled(&mut self, is_scrolling: bool, scroller: &impl Scroller) -> bool {
        let offset = scroller.offset();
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

    /// A line is in the page. While the user scrolls it waits for [`UnitRows::measured`].
    pub fn mounted(&mut self, index: usize, height: f64, scroller: &impl Scroller) -> bool {
        let Some(unit) = self.units.get(index) else {
            return false;
        };
        let known = self.sizes.get(&unit.key).copied();
        if known.is_some() {
            self.remounted.insert(unit.key.clone());
        }
        if self.is_scrolling {
            return false;
        }
        let height = known.unwrap_or(height);
        let is_changed = self.resize(index, height, false, false, scroller).0;
        if is_changed {
            self.retry_clamped(scroller);
        }
        is_changed
    }

    /// Lines were measured together.
    pub fn measured(&mut self, lines: &[(usize, f64)], scroller: &impl Scroller) -> bool {
        let (mut is_changed, mut has_scrolled) = (false, false);
        for (index, height) in lines {
            let Some(unit) = self.units.get(*index) else {
                continue;
            };
            let is_remounted = self.remounted.remove(&unit.key);
            let (changed, scrolled) = self.resize(*index, *height, is_remounted, has_scrolled, scroller);
            is_changed |= changed;
            has_scrolled |= scrolled;
        }
        if is_changed {
            self.retry_clamped(scroller);
        }
        is_changed
    }

    /// Takes the height of a line. A line above the view that is higher than thought would push the view down, so the
    /// list scrolls along. The answer is whether the height is new, and whether it scrolled.
    fn resize(
        &mut self,
        index: usize,
        height: f64,
        is_remounted: bool,
        has_scrolled: bool,
        scroller: &impl Scroller,
    ) -> (bool, bool) {
        let Some(key) = self.units.get(index).map(|unit| unit.key.clone()) else {
            return (false, false);
        };
        let known = self.size(index);
        let change = height - known;
        if change == 0.0 {
            self.sizes.entry(key).or_insert(height);
            return (false, false);
        }
        // As in the original, lines before it count with their new height only once the list has scrolled.
        let moved = self
            .pending
            .iter()
            .filter(|(line, _)| has_scrolled && *line < index);
        let start = self.start(index) + moved.map(|(_, change)| change).sum::<f64>();
        let is_above = if is_remounted || !self.sizes.contains_key(&key) {
            start < self.offset
        } else {
            start + known <= self.offset && self.direction != Some(ScrollDirection::Backward)
        };
        self.sizes.insert(key, height);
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
        (target > max_at_write + 0.5).then_some(Clamped { target, max_at_write })
    }

    /// Scrolls the rest of the way once the page is higher. The answer is whether it did.
    fn retry_clamped(&mut self, scroller: &impl Scroller) -> bool {
        let max = scroller.max_offset();
        let Some(clamped) = self.clamped.filter(|clamped| max > clamped.max_at_write + 0.5) else {
            return false;
        };
        self.clamped = Self::clamped_by(clamped.target, scroller);
        self.write(clamped.target, scroller);
        true
    }

    /// The lines of the last [`UnitRows::draw`] are in the page.
    pub fn drawn(&mut self, scroller: &impl Scroller) -> bool {
        if self.retry_clamped(scroller) {
            return false;
        }
        let target = self.clamped.map_or(self.offset, |clamped| clamped.target);
        let total = self.total();
        let is_drawn = self.drawn_end == Some(total);
        let is_unscrollable = total <= self.outer && is_drawn && scroller.max_offset() <= 0.5;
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// An element of 300 pixels.
    #[derive(Default)]
    struct Element {
        offset: Cell<f64>,
        content: Cell<f64>,
    }

    impl Scroller for Element {
        fn offset(&self) -> f64 {
            self.offset.get()
        }

        fn outer(&self) -> f64 {
            300.0
        }

        fn max_offset(&self) -> f64 {
            (self.content.get() - 300.0).max(0.0)
        }

        fn scroll_to(&self, offset: f64) {
            self.offset.set(offset.clamp(0.0, self.max_offset()));
        }
    }

    fn units(names: impl IntoIterator<Item = usize>) -> Vec<Unit> {
        let unit = |name| Unit {
            key: format!("row:{name}"),
            estimate: 100.0,
        };
        names.into_iter().map(unit).collect()
    }

    /// Draws, and gives the element the height of all lines.
    fn draw(rows: &mut UnitRows, element: &Element, units: Vec<Unit>) -> Shown {
        let shown = rows.draw(units);
        element.content.set(shown.total);
        shown
    }

    fn attached(count: usize) -> (UnitRows, Element) {
        let (mut rows, element) = (UnitRows::default(), Element::default());
        assert!(draw(&mut rows, &element, units(0..count)).starts.is_empty());
        assert!(rows.attach(&element));
        (rows, element)
    }

    #[test]
    fn draws_the_lines_in_view_and_six_around_them() {
        let (mut rows, element) = attached(50);
        let shown = draw(&mut rows, &element, units(0..50));
        assert_eq!((shown.first, shown.starts.len()), (0, 9));
        element.scroll_to(2000.0);
        assert!(rows.scrolled(true, &element));
        let shown = draw(&mut rows, &element, units(0..50));
        assert_eq!((shown.first, shown.starts.len()), (14, 15));
        assert!((shown.starts[0] - 1400.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_height_goes_with_its_line() {
        let (mut rows, element) = attached(3);
        draw(&mut rows, &element, units(0..3));
        assert!(rows.mounted(0, 250.0, &element));
        let shown = draw(&mut rows, &element, units([2, 0, 1]));
        assert_eq!(shown.starts, [0.0, 100.0, 350.0]);
        assert!((shown.total - 450.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_line_above_the_view_that_grows_moves_the_view_along() {
        let (mut rows, element) = attached(50);
        draw(&mut rows, &element, units(0..50));
        element.scroll_to(2000.0);
        rows.scrolled(true, &element);
        draw(&mut rows, &element, units(0..50));
        assert!(rows.measured(&[(14, 130.0), (20, 130.0), (21, 130.0)], &element));
        // Line 20 starts at the edge of the view once line 14 pushed it down, so only the first one counts.
        assert!((element.offset() - 2030.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_list_that_shrinks_to_fit_starts_at_the_top() {
        let (mut rows, element) = attached(50);
        draw(&mut rows, &element, units(0..50));
        element.scroll_to(2000.0);
        rows.scrolled(true, &element);
        rows.scrolled(false, &element);
        draw(&mut rows, &element, units(0..2));
        element.scroll_to(0.0);
        assert!(rows.drawn(&element));
        let shown = draw(&mut rows, &element, units(0..2));
        assert_eq!((shown.first, shown.starts.len()), (0, 2));
    }
}
