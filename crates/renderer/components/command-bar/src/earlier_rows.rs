//! Which rows of the Earlier list are drawn.
//!
//! This is what the list uses of `@tanstack/react-virtual`: rows with a key and a height of their own, each at its
//! place in an element that scrolls, and one row that stays drawn wherever the list is scrolled to. The table of
//! `ui-common` has rows of one kind, known by their place.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, Listener, SizeWatch, use_element_ref};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

/// Rows drawn above and below the ones in view.
const OVERSCAN: usize = 6;

/// A row of the list, and how high it is before it was measured.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowKind {
    pub key: String,
    pub height: f64,
}

/// A row to draw, and how far down it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlacedRow {
    pub index: usize,
    pub start: f64,
}

#[derive(Debug, Default)]
struct Layout {
    rows: Vec<RowKind>,
    /// The measured heights, by key.
    heights: HashMap<String, f64>,
    /// The height of the element. Zero until it is in the page.
    outer: f64,
    offset: f64,
}

impl Layout {
    fn height(&self, row: &RowKind) -> f64 {
        self.heights.get(&row.key).copied().unwrap_or(row.height)
    }

    /// Where each row starts, and at the end where the last one ends.
    fn starts(&self) -> Vec<f64> {
        let mut end = 0.0;
        let ends = self.rows.iter().map(|row| {
            end += self.height(row);
            end
        });
        std::iter::once(0.0).chain(ends).collect()
    }

    /// The first and the last row in view.
    fn in_view(&self, starts: &[f64]) -> Option<(usize, usize)> {
        let last = self.rows.len().checked_sub(1)?;
        if self.outer == 0.0 {
            return None;
        }
        let begins = starts.get(..=last).unwrap_or_default();
        let offset = self.offset;
        let first = begins
            .partition_point(|start| *start <= offset)
            .saturating_sub(1);
        let below = begins.partition_point(|start| *start < offset + self.outer);
        Some((first, below.saturating_sub(1).max(first)))
    }

    /// The rows to draw, with the one that stays, and the height of all.
    fn place(&self, stays: Option<usize>) -> (Vec<PlacedRow>, f64) {
        let starts = self.starts();
        let total = starts.last().copied().unwrap_or_default();
        let Some((first, last)) = self.in_view(&starts) else {
            return (Vec::new(), total);
        };
        let first = first.saturating_sub(OVERSCAN);
        let last = (last + OVERSCAN).min(self.rows.len() - 1);
        let stays = stays.filter(|index| *index < self.rows.len());
        let before = stays.filter(|index| *index < first);
        let after = stays.filter(|index| *index > last);
        let placed = before.into_iter().chain(first..=last).chain(after);
        let placed = placed.map(|index| PlacedRow {
            index,
            start: starts.get(index).copied().unwrap_or_default(),
        });
        (placed.collect(), total)
    }

    /// Takes the height of a row. The answer is by how much the list has to scroll, when it is new: a row above the
    /// view that is higher than thought would push the view down.
    fn measure(&mut self, index: usize, height: f64) -> Option<f64> {
        let row = self.rows.get(index)?;
        let (known, key) = (self.height(row), row.key.clone());
        self.heights.insert(key, height);
        let change = height - known;
        if change == 0.0 {
            return None;
        }
        let start = self.starts().get(index).copied().unwrap_or_default();
        Some(if start < self.offset { change } else { 0.0 })
    }
}

/// The rows of one list, and what in the page changes them.
#[derive(Clone)]
pub(crate) struct EarlierRows {
    layout: Rc<RefCell<Layout>>,
    pub scroller: ElementRef,
    watch: Rc<RefCell<Option<(Listener, SizeWatch)>>>,
    /// The rows in view when the list was last drawn.
    drawn: Rc<Cell<Option<(usize, usize)>>>,
    redraw: Signal<u32>,
}

/// The rows of a list with these, where `stays` is drawn also when it is out of view. It gives the rows to draw and
/// the height of all.
pub(crate) fn use_earlier_rows(
    rows: Vec<RowKind>,
    stays: Option<usize>,
) -> (EarlierRows, Vec<PlacedRow>, f64) {
    let scroller = use_element_ref();
    let redraw = use_signal(|| 0);
    let list = use_hook(|| EarlierRows {
        layout: Rc::default(),
        scroller,
        watch: Rc::default(),
        drawn: Rc::default(),
        redraw,
    });
    // What listens has the rows in it, and the rows have what listens. Neither goes by itself.
    use_drop({
        let watch = Rc::clone(&list.watch);
        move || drop(watch.take())
    });
    // Read here, so the list is drawn again when other rows are in view.
    let _ = redraw();
    let (placed, total) = {
        let mut layout = list.layout.borrow_mut();
        layout.rows = rows;
        list.drawn.set(layout.in_view(&layout.starts()));
        layout.place(stays)
    };
    (list, placed, total)
}

fn row_height(row: &WebElement) -> f64 {
    let row = row.dyn_ref::<HtmlElement>();
    row.map_or(0.0, |row| f64::from(row.offset_height()))
}

impl EarlierRows {
    fn draw_again(&self) {
        let mut redraw = self.redraw;
        redraw += 1;
    }

    /// Reads where the element stands, and draws again when other rows are in view.
    fn look(&self) {
        let Some(scroller) = self.scroller.get() else {
            return;
        };
        let in_view = {
            let mut layout = self.layout.borrow_mut();
            layout.outer = f64::from(scroller.client_height());
            layout.offset = page::scroll_offset(&scroller, "scrollTop");
            layout.in_view(&layout.starts())
        };
        if in_view != self.drawn.get() {
            self.draw_again();
        }
    }

    fn measure(&self, index: usize, height: f64) {
        let change = self.layout.borrow_mut().measure(index, height);
        let Some(change) = change else {
            return;
        };
        if change != 0.0
            && let Some(scroller) = self.scroller.get()
        {
            let offset = page::scroll_offset(&scroller, "scrollTop") + change;
            self.layout.borrow_mut().offset = offset;
            scroll_to(&scroller, offset);
        }
        self.draw_again();
    }

    /// The element that scrolls is in the page.
    pub fn attach(&self, event: &MountedEvent) {
        self.scroller.keep(event);
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scrolled = self.clone();
        let scroll = Listener::bubble(&element, "scroll", move |_| scrolled.look());
        let resized = self.clone();
        let sizes = SizeWatch::of_each(move |changed| {
            resized.look();
            for changed in changed {
                let index = changed.element.get_attribute("data-index");
                // A row that has just left the page says 0.
                if let Some(index) = index.and_then(|index| index.parse().ok())
                    && changed.element.is_connected()
                {
                    resized.measure(index, changed.height.round());
                }
            }
        });
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        self.watch.replace(sizes.map(|sizes| (scroll, sizes)));
        self.look();
    }

    /// A row is in the page.
    pub fn mounted(&self, index: usize, event: &MountedEvent) {
        let Some(row) = page::mounted(event) else {
            return;
        };
        if let Some((_, sizes)) = &*self.watch.borrow() {
            sizes.watch(&row);
        }
        self.measure(index, row_height(&row));
    }

    /// Goes back to the first row.
    pub fn scroll_to_top(&self) {
        if let Some(scroller) = self.scroller.get() {
            scroll_to(&scroller, 0.0);
        }
    }
}

fn scroll_to(scroller: &WebElement, offset: f64) {
    let options = web_sys::ScrollToOptions::new();
    options.set_top(offset);
    scroller.scroll_to_with_scroll_to_options(&options);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of 46, with a heading of 32 at the third place.
    fn layout(count: usize, outer: f64, offset: f64) -> Layout {
        let row = |index: usize| RowKind {
            key: index.to_string(),
            height: if index == 2 { 32.0 } else { 46.0 },
        };
        Layout {
            rows: (0..count).map(row).collect(),
            outer,
            offset,
            ..Layout::default()
        }
    }

    fn indexes(layout: &Layout, stays: Option<usize>) -> Vec<usize> {
        layout.place(stays).0.iter().map(|row| row.index).collect()
    }

    #[test]
    fn nothing_is_drawn_before_the_list_has_a_height() {
        assert_eq!(layout(5, 0.0, 0.0).place(None), (Vec::new(), 216.0));
        assert_eq!(layout(0, 100.0, 0.0).place(None), (Vec::new(), 0.0));
    }

    #[test]
    fn six_more_rows_are_drawn_on_each_side() {
        assert_eq!(
            indexes(&layout(40, 100.0, 0.0), None),
            (0..=8).collect::<Vec<_>>()
        );
        // 446 is the start of the row at 10.
        assert_eq!(
            indexes(&layout(40, 92.0, 446.0), None),
            (4..=17).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_row_that_is_edited_stays() {
        let near_top = indexes(&layout(40, 92.0, 0.0), Some(30));
        assert_eq!(near_top.last(), Some(&30));
        let near_end = indexes(&layout(40, 92.0, 1200.0), Some(1));
        assert_eq!(near_end.first(), Some(&1));
        assert_eq!(
            indexes(&layout(40, 100.0, 0.0), Some(3)),
            (0..=8).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_row_above_the_view_that_is_higher_scrolls_the_list_along() {
        let mut layout = layout(40, 92.0, 446.0);
        assert_eq!(layout.measure(20, 60.0), Some(0.0));
        assert_eq!(layout.measure(1, 50.0), Some(4.0));
        assert_eq!(layout.measure(1, 50.0), None);
        assert_eq!(layout.measure(99, 50.0), None);
        assert_eq!(layout.starts().get(2), Some(&96.0));
    }
}
