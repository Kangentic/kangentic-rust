//! Where the characters of a drawn row are. A port of `viewLine.js` and `rangeUtil.js`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use web_sys::{DomRectList, Element, HtmlElement, Range};

use super::layer::RowLayer;
use crate::view::draw::overlays::{Measure, Measured, Piece, joined};
use crate::view::pane::{DrawnRow, LONGEST_LINE};
use crate::view::scroll::{float, round, whole};
use crate::view::text::wrap::as_float;

/// How many characters a sum of widths is still exact for.
const EXACT: usize = 300;

/// A row in view, with what was read about it so far.
pub(in crate::page) struct RowText {
    pub row: DrawnRow,
    pub html: Rc<str>,
    /// Whether all of its characters are as wide as a space.
    is_even: bool,
    is_blank: bool,
    width: Cell<Option<i64>>,
    lefts: RefCell<HashMap<usize, f64>>,
}

impl RowText {
    pub(in crate::page) fn new(mut row: DrawnRow, is_monospace: bool) -> Self {
        let foreign = row.line.foreign;
        Self {
            html: std::mem::take(&mut row.line.html).into(),
            is_even: is_monospace && row.is_ascii && !foreign.before && !foreign.after,
            is_blank: String::from_utf16_lossy(&row.shown.text).trim().is_empty(),
            width: Cell::new(None),
            lefts: RefCell::new(HashMap::new()),
            row,
        }
    }

    fn length(&self) -> usize {
        self.row.shown.text.len()
    }

    /// Whether its width needs no look at the page.
    pub(in crate::page) fn width_is_known(&self) -> bool {
        self.width.get().is_some() || (self.is_even && self.length() < EXACT)
    }
}

pub(in crate::page) struct Reader<'view> {
    pub texts: &'view VecDeque<RowText>,
    pub first: usize,
    pub lines: &'view RowLayer,
    /// How wide a space is.
    pub space: f64,
    pub range: &'view Range,
    /// Where the range rests, so that it does not stay in the text.
    pub resting: &'view HtmlElement,
    /// Set when the browser refused to say where a character is.
    missed: &'view Cell<bool>,
    /// Where the text starts in the window, and how much larger the window shows it.
    frame: Option<(f64, f64)>,
    pub looked: bool,
}

fn children_at(target: &Element, index: usize) -> Option<Element> {
    target.children().item(u32::try_from(index).ok()?)
}

fn length_of(node: &web_sys::Node) -> usize {
    node.text_content()
        .map_or(0, |text| text.encode_utf16().count())
}

impl<'view> Reader<'view> {
    pub(in crate::page) fn new(
        texts: &'view VecDeque<RowText>,
        first: usize,
        lines: &'view RowLayer,
        space: f64,
        range: &'view Range,
        resting: &'view HtmlElement,
        missed: &'view Cell<bool>,
    ) -> Self {
        Self {
            texts,
            first,
            lines,
            space,
            range,
            resting,
            missed,
            frame: None,
            looked: false,
        }
    }

    fn text(&self, row: usize) -> Option<&'view RowText> {
        self.texts.get(row.checked_sub(self.first)?)
    }

    fn span(&self, row: usize) -> Option<Element> {
        self.lines.element(row)?.first_element_child()
    }

    pub(in crate::page) fn width(&mut self, row: usize) -> i64 {
        let Some(text) = self.text(row) else {
            return 0;
        };
        if text.is_even && text.length() < EXACT {
            let columns = text.row.line.places.columns_before(text.length());
            return whole(round(self.space * as_float(columns)));
        }
        if let Some(width) = text.width.get() {
            return width;
        }
        let span: Option<HtmlElement> = self.span(row).and_then(|span| span.dyn_into().ok());
        let width = i64::from(span.map_or(0, |span| span.offset_width()));
        self.looked = true;
        text.width.set(Some(width));
        width
    }

    fn sum(&self, text: &RowText, offset: usize) -> f64 {
        self.space * as_float(text.row.line.places.columns_before(offset))
    }

    fn left_in_even(&mut self, row: usize, text: &RowText, offset: usize) -> f64 {
        if offset < EXACT {
            return self.sum(text, offset);
        }
        // From the last place that was read, so that a small error does not add up.
        let read_at = offset / EXACT * EXACT;
        let known = text.lefts.borrow().get(&read_at).copied();
        let read = known.or_else(|| self.read_left(row, text, read_at));
        read.map_or(self.sum(text, offset), |left| {
            text.lefts.borrow_mut().insert(read_at, left);
            left + self.sum(text, offset) - self.sum(text, read_at)
        })
    }

    fn read_left(&mut self, row: usize, text: &RowText, offset: usize) -> Option<f64> {
        let place = text.row.line.places.at(offset);
        let at = (place.part, place.character);
        let pieces = self.read(&self.span(row)?, at, at)?;
        pieces.first().map(|piece| piece.left)
    }

    fn left(&mut self, row: usize, text: &RowText, offset: usize) -> Option<f64> {
        let is_left_to_right = !text.row.is_right_to_left;
        let foreign = text.row.line.foreign;
        if text.row.line.places.is_empty() {
            // Nothing is in it, or it had a place for that.
            return Some(0.0);
        }
        if is_left_to_right && let Some(left) = text.lefts.borrow().get(&offset) {
            return Some(*left);
        }
        let is_whole = offset == text.length();
        let left =
            if is_left_to_right && is_whole && text.is_blank && !foreign.before && !foreign.after {
                // A line of blanks has its width set.
                float(self.width(row))
            } else {
                let left = self.read_left(row, text, offset)?;
                let expected = round(self.sum(text, offset));
                if text.row.is_ascii && (expected - left).abs() <= 1.0 {
                    expected
                } else {
                    left
                }
            };
        if is_left_to_right {
            text.lefts.borrow_mut().insert(offset, left);
        }
        Some(left)
    }

    /// `readHorizontalRanges`: the pieces between two places, each a span and a character in it.
    fn read(
        &mut self,
        target: &Element,
        start: (usize, usize),
        end: (usize, usize),
    ) -> Option<Vec<Piece>> {
        let last = usize::try_from(target.children().length())
            .ok()?
            .checked_sub(1)?;
        let (start, mut end) = ((start.0.min(last), start.1), (end.0.min(last), end.1));
        // The browser does not measure the start of a span well, so the end of the one before stands for it.
        if start.0 != end.0 && end.0 > 0 && end.1 == 0 {
            end = (end.0 - 1, usize::MAX);
        }
        // A span without a text comes from a kind of mark the app has none of, so the original's way around it is not here.
        let text_at = |place: (usize, usize)| children_at(target, place.0)?.first_child();
        let (start_text, end_text) = (text_at(start)?, text_at(end)?);
        let offset = |node: &web_sys::Node, wanted: usize| {
            u32::try_from(wanted.min(length_of(node))).unwrap_or(u32::MAX)
        };
        let is_set = self
            .range
            .set_start(&start_text, offset(&start_text, start.1))
            .and_then(|()| self.range.set_end(&end_text, offset(&end_text, end.1)));
        if is_set.is_err() {
            self.missed.set(true);
        }
        let rects = is_set.ok().and_then(|()| self.range.get_client_rects());
        // It is only out of the way there, so nothing is lost when it cannot be.
        self.range.select_node_contents(self.resting).ok();
        self.pieces(&rects?)
    }

    fn pieces(&mut self, rects: &DomRectList) -> Option<Vec<Piece>> {
        self.looked = true;
        let (start, scale) = *self.frame.get_or_insert_with(|| {
            let element = &self.lines.node.element;
            let rect = element.get_bounding_client_rect();
            let width = f64::from(element.offset_width());
            let scale = if width == 0.0 {
                1.0
            } else {
                rect.width() / width
            };
            (rect.left(), scale)
        });
        let pieces = (0..rects.length())
            .filter_map(|index| rects.item(index))
            .map(|rect| Piece {
                left: ((rect.left() - start) / scale).max(0.0),
                width: rect.width() / scale,
            });
        Some(joined(pieces.collect())).filter(|pieces| !pieces.is_empty())
    }
}

impl Measure for Reader<'_> {
    fn pieces(&mut self, row: usize, from: usize, to: usize) -> Option<Measured> {
        let text = self.text(row)?;
        let offset = |column: usize| column.saturating_sub(1).min(text.length());
        let (from, to) = (offset(from), offset(to));
        if from > LONGEST_LINE && to > LONGEST_LINE {
            return Some(Measured {
                pieces: vec![Piece {
                    left: float(self.width(row)),
                    width: 0.0,
                }],
                is_past_end: true,
            });
        }
        let (from, to) = (from.min(LONGEST_LINE), to.min(LONGEST_LINE));
        let pieces = if text.is_even {
            let left = self.left_in_even(row, text, from);
            let right = self.left_in_even(row, text, to);
            vec![Piece {
                left,
                width: right - left,
            }]
        } else if !text.row.is_right_to_left || from == to {
            let left = self.left(row, text, from)?;
            let right = self.left(row, text, to)?;
            vec![Piece {
                left,
                width: right - left,
            }]
        } else {
            let places = &text.row.line.places;
            let (start, end) = (places.at(from), places.at(to));
            let (start, end) = ((start.part, start.character), (end.part, end.character));
            self.read(&self.span(row)?, start, end)?
        };
        Some(Measured {
            pieces,
            is_past_end: false,
        })
    }
}
