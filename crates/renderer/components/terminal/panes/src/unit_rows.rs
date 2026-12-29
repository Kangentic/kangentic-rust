//! Which lines of the monitor are drawn and where: [`MeasuredRows`] with lines that are known by their keys, so a
//! height goes with its line when the sessions are sorted anew.

use std::borrow::Cow;

use kangentic_virtual_list::measured_rows::{self, MeasuredRows, Rows};

use crate::scroller::Scroller;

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

#[derive(Debug, Default)]
struct Units(Vec<Unit>);

impl Rows for Units {
    type Key = String;
    const OVERSCAN: usize = 6;
    const DRAWS_FOR_SCROLL: bool = false;

    fn count(&self) -> usize {
        self.0.len()
    }

    fn key(&self, index: usize) -> Cow<'_, String> {
        Cow::Borrowed(&self.0[index].key)
    }

    fn estimated_height(&self, index: usize) -> f64 {
        self.0[index].estimate
    }
}

/// The element of the monitor, as the lines ask it.
struct Scrolled<'a, Element>(&'a Element);

impl<Element: Scroller> measured_rows::Scroller for Scrolled<'_, Element> {
    fn max_offset(&self) -> f64 {
        self.0.max_offset()
    }

    fn scroll_to(&self, offset: f64) {
        self.0.scroll_to(offset);
    }

    fn height_unknown(&self) {
        self.0.height_unknown();
    }
}

/// Like [`MeasuredRows`], each method that answers says whether to draw again.
#[derive(Debug, Default)]
pub(crate) struct UnitRows(MeasuredRows<Units>);

impl UnitRows {
    /// The lines to draw now.
    pub fn draw(&mut self, units: Vec<Unit>) -> Shown {
        let drawn = self.0.draw(Units(units));
        let total = self.0.total_size();
        drawn.map_or(
            Shown {
                total,
                ..Shown::default()
            },
            |drawn| Shown {
                first: drawn.first,
                starts: (drawn.first..=drawn.last)
                    .map(|index| self.0.start(index))
                    .collect(),
                total,
            },
        )
    }

    /// The element is in the page.
    pub fn attach(&mut self, scroller: &impl Scroller) -> bool {
        self.0
            .attach_at(scroller.outer(), scroller.offset(), &Scrolled(scroller))
    }

    /// The element has another height.
    pub fn resize_outer(&mut self, scroller: &impl Scroller) -> bool {
        self.0.resize_outer(scroller.outer())
    }

    /// The page says where the element is scrolled to: at each step, and once more when it rests.
    pub fn scrolled(&mut self, is_scrolling: bool, scroller: &impl Scroller) -> bool {
        self.0
            .scrolled(scroller.offset(), is_scrolling, &Scrolled(scroller))
    }

    /// A line is in the page.
    pub fn mounted(&mut self, index: usize, height: f64, scroller: &impl Scroller) -> bool {
        self.0.mounted(index, height, &Scrolled(scroller))
    }

    /// Lines were measured together.
    pub fn measured(&mut self, lines: &[(usize, f64)], scroller: &impl Scroller) -> bool {
        self.0.measured(lines, &Scrolled(scroller))
    }

    /// The lines of the last [`UnitRows::draw`] are in the page.
    pub fn drawn(&mut self, scroller: &impl Scroller) -> bool {
        self.0.drawn(&Scrolled(scroller))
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
