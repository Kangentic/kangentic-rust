//! What is selected, and the text it copies.
//!
//! Follows `browser/services/SelectionService.ts` and `browser/selection/SelectionModel.ts` of xterm.js.
//! Copyright (c) 2017 The xterm.js authors. MIT License.

use std::cell::Cell;
use std::rc::Rc;

use crate::input::Platform;
use crate::model::Content;
use crate::model::line::Line;

/// A cell: a column, and a line counted from the top of the history. Both start at 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// xterm keeps the ends it last told the page about as the same objects it goes on changing, so a
/// selection that moved up with its lines still counts as told.
pub(crate) type Place = Rc<Cell<Point>>;

fn place(x: i32, y: i32) -> Place {
    Rc::new(Cell::new(Point { x, y }))
}

/// What a drag selects by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Unit {
    #[default]
    Character,
    Word,
    Line,
    Column,
}

/// A selection from `start` up to but not including the cell at `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: Point,
    pub end: Point,
    /// A box of columns, not whole lines in between.
    pub is_box: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Selection {
    start: Option<Place>,
    end: Option<Place>,
    /// How much a double or triple click took, which a drag never gives up.
    length: i32,
    is_all: bool,
    unit: Unit,
    told_start: Option<Place>,
    told_end: Option<Place>,
    was_told: bool,
}

/// What ends a word, besides an empty cell.
const SEPARATORS: &str = " ()[]{}',\"`";
const NON_BREAKING_SPACE: char = '\u{a0}';

struct Word {
    start: i32,
    length: i32,
}

fn is_separator(line: &Line, column: i32) -> bool {
    let column = column as usize;
    if line.width(column) == 0 {
        return false;
    }
    let mut text = String::new();
    line.push_text(column, &mut text);
    SEPARATORS.contains(&text)
}

fn is_blank(text: &[u16]) -> bool {
    char::decode_utf16(text.iter().copied()).all(|code| {
        code.is_ok_and(|code| (code.is_whitespace() && code != '\u{85}') || code == '\u{feff}')
    })
}

/// Whether a word that reaches the end of the line above a row goes on in the row.
fn goes_on(content: &Content, row: i32) -> bool {
    let buffer = content.buffer();
    let last_column = content.columns() - 1;
    buffer
        .line_at(row)
        .is_some_and(|line| line.is_wrapped && !line.is_space(0))
        && buffer
            .line_at(row - 1)
            .is_some_and(|above| !above.is_space(last_column))
}

/// The word at a cell. It can start before column 0 or run past the last one, when its line is wrapped.
///
/// xterm goes round its ring of lines, so a word that fills every line has no end there. Here it begins with the first line
/// at the latest, and has at most as many lines as there are.
fn word_at(content: &Content, at: Point, allows_blank: bool) -> Option<Word> {
    let columns = content.columns() as i32;
    let mut word = word_on_line(content, at, allows_blank)?;
    let (mut start, mut end) = (word.start, word.start + word.length);
    let mut more_lines = content.buffer().lines.len() - 1;

    let (x, mut y) = (columns - 1, at.y);
    while start == 0
        && y > 0
        && goes_on(content, y)
        && let Some(part) = word_on_line(content, Point { x, y: y - 1 }, false)
    {
        word.start -= columns - part.start;
        word.length += columns - part.start;
        start = part.start;
        y -= 1;
        more_lines -= 1;
    }
    let (x, mut y) = (0, at.y);
    while end == columns
        && more_lines > 0
        && goes_on(content, y + 1)
        && let Some(part) = word_on_line(content, Point { x, y: y + 1 }, false)
    {
        word.length += part.length;
        end = part.start + part.length;
        y += 1;
        more_lines -= 1;
    }
    Some(word)
}

/// The part of a word that is on one line.
fn word_on_line(content: &Content, at: Point, allows_blank: bool) -> Option<Word> {
    const SPACE: Option<&u16> = Some(&0x20);
    let columns = content.columns() as i32;
    if at.x >= columns {
        return None;
    }
    let buffer = content.buffer();
    let line = buffer.line_at(at.y)?;
    let text: Vec<u16> = line.text(false, 0, None).encode_utf16().collect();
    let letter = |index: i32| {
        usize::try_from(index)
            .ok()
            .and_then(|index| text.get(index))
    };
    let units = |column: i32| line.units(column as usize) as i32;
    let width = |column: i32| line.width(column as usize);
    let count = text.len() as i32;

    let mut start = at.x;
    for column in 0..=at.x {
        if width(column) == 0 {
            start -= 1;
        } else if units(column) > 1 && column != at.x {
            start += units(column) - 1;
        }
    }
    let mut end = start;
    let offset = at.x - start;
    let (mut wide_before, mut wide_after, mut long_before, mut long_after) = (0, 0, 0, 0);
    if letter(start) == SPACE {
        while start > 0 && letter(start - 1) == SPACE {
            start -= 1;
        }
        while end < count && letter(end + 1) == SPACE {
            end += 1;
        }
    } else {
        let (mut first, mut last) = (at.x, at.x);
        if width(first) == 0 {
            wide_before += 1;
            first -= 1;
        }
        if width(last) == 2 {
            wide_after += 1;
            last += 1;
        }
        if units(last) > 1 {
            long_after += units(last) - 1;
            end += units(last) - 1;
        }
        while first > 0 && start > 0 && !is_separator(line, first - 1) {
            if width(first - 1) == 0 {
                wide_before += 1;
                first -= 1;
            } else if units(first - 1) > 1 {
                long_before += units(first - 1) - 1;
                start -= units(first - 1) - 1;
            }
            start -= 1;
            first -= 1;
        }
        while last < line.len() as i32 && end + 1 < count && !is_separator(line, last + 1) {
            let length = units(last + 1);
            if width(last + 1) == 2 {
                wide_after += 1;
                last += 1;
            } else if length > 1 {
                long_after += length - 1;
                end += length - 1;
            }
            end += 1;
            last += 1;
        }
    }
    end += 1;

    let slice = |index: i32| (index.max(0) as usize).min(text.len());
    if !allows_blank && is_blank(text.get(slice(start)..slice(end)).unwrap_or_default()) {
        return None;
    }
    Some(Word {
        start: start + offset - wide_before + long_before,
        length: columns.min(end - start + wide_before + wide_after - long_before - long_after),
    })
}

impl Selection {
    pub(crate) fn clear(&mut self) {
        self.start = None;
        self.end = None;
        self.is_all = false;
        self.length = 0;
    }

    fn is_reversed(&self) -> bool {
        match (&self.start, &self.end) {
            (Some(start), Some(end)) => {
                let (start, end) = (start.get(), end.get());
                (start.y, start.x) > (end.y, end.x)
            }
            _ => false,
        }
    }

    fn first(&self) -> Option<Place> {
        if self.is_all {
            Some(place(0, 0))
        } else if self.is_reversed() {
            self.end.clone()
        } else {
            self.start.clone()
        }
    }

    fn last(&self, content: &Content) -> Option<Place> {
        let columns = content.columns() as i32;
        if self.is_all {
            return Some(place(
                columns,
                content.buffer().base + content.rows() as i32 - 1,
            ));
        }
        let start = self.start.as_ref()?.get();
        let reach = start.x.saturating_add(self.length);
        let Some(end) = self.end.as_ref().filter(|_| !self.is_reversed()) else {
            if reach <= columns {
                return Some(place(reach, start.y));
            }
            return Some(if reach % columns == 0 {
                place(columns, start.y + reach / columns - 1)
            } else {
                place(reach % columns, start.y + reach / columns)
            });
        };
        if self.length != 0 && end.get().y == start.y {
            return Some(if reach > columns {
                place(reach % columns, start.y + reach / columns)
            } else {
                place(reach.max(end.get().x), start.y)
            });
        }
        Some(Rc::clone(end))
    }

    /// The selected range. It can be empty, as after one click.
    fn ends(&self, content: &Content) -> Option<(Point, Point)> {
        Some((self.first()?.get(), self.last(content)?.get()))
    }

    pub(crate) fn range(&self, content: &Content) -> Option<Range> {
        let (start, end) = self.ends(content)?;
        (start != end).then_some(Range {
            start,
            end,
            is_box: self.unit == Unit::Column,
        })
    }

    pub(crate) fn text(&self, content: &Content, platform: Platform) -> String {
        let Some((start, end)) = self.ends(content) else {
            return String::new();
        };
        let line_text = |row: i32, from: i32, to: Option<i32>| {
            content.buffer().line_at(row).map_or(String::new(), |line| {
                line.text(true, from.max(0) as usize, to.map(|to| to.max(0) as usize))
            })
        };
        let mut lines: Vec<String> = Vec::new();
        if self.unit == Unit::Column {
            if start.x == end.x {
                return String::new();
            }
            let (left, right) = (start.x.min(end.x), start.x.max(end.x));
            lines.extend((start.y..=end.y).map(|row| line_text(row, left, Some(right))));
        } else {
            lines.push(line_text(
                start.y,
                start.x,
                (start.y == end.y).then_some(end.x),
            ));
            for row in start.y + 1..=end.y {
                let text = line_text(row, 0, (row == end.y).then_some(end.x));
                let is_wrapped = content
                    .buffer()
                    .line_at(row)
                    .is_some_and(|line| line.is_wrapped);
                match lines.last_mut() {
                    Some(last) if is_wrapped => last.push_str(&text),
                    _ => lines.push(text),
                }
            }
        }
        let line_end = if platform == Platform::Windows {
            "\r\n"
        } else {
            "\n"
        };
        lines.join(line_end).replace(NON_BREAKING_SPACE, " ")
    }

    pub(crate) const fn select_all(&mut self) {
        self.is_all = true;
    }

    pub(crate) fn select(&mut self, at: Point, length: i32) {
        self.clear();
        self.start = Some(place(at.x, at.y));
        self.length = length;
    }

    pub(crate) fn contains(&self, content: &Content, at: Point) -> bool {
        self.ends(content).is_some_and(|(start, end)| {
            let is_after = at.y > start.y || (at.y == start.y && at.x >= start.x);
            let is_before = at.y < end.y || (at.y == end.y && at.x < end.x);
            is_after && is_before
        })
    }

    /// Whether the page should hear that the selection changed since it last did.
    pub(crate) fn tell(&mut self, content: &Content) -> bool {
        let (first, last) = (self.first(), self.last(content));
        let ends = first.as_ref().zip(last.as_ref());
        let has_selection = ends.is_some_and(|(first, last)| first.get() != last.get());
        let is_news = if has_selection {
            self.told_start != first || self.told_end != last
        } else {
            self.was_told
        };
        if is_news {
            (self.told_start, self.told_end) = (first, last);
            self.was_told = has_selection;
        }
        is_news
    }

    /// Lines were dropped from the top of the history.
    pub(crate) fn trim(&mut self, count: i32) {
        for end in [&self.start, &self.end].into_iter().flatten() {
            let Point { x, y } = end.get();
            end.set(Point { x, y: y - count });
        }
        let is_gone = |end: &Option<Place>| end.as_ref().is_some_and(|end| end.get().y < 0);
        if is_gone(&self.end) {
            self.clear();
        } else if is_gone(&self.start) {
            // xterm keeps the length of a word or line that lost its start, so it now covers other text.
            self.start = Some(place(0, 0));
        }
    }

    /// Takes the selection up to a cell, for a click with Shift held.
    pub(crate) fn extend(&mut self, at: Point) {
        if self.start.is_some() {
            self.end = Some(place(at.x, at.y));
        }
    }

    /// Starts a selection at a cell. Returns whether the page should hear that the old one is gone.
    pub(crate) fn press(&mut self, content: &Content, at: Point, is_box: bool) -> bool {
        let had_selection = self.range(content).is_some();
        self.length = 0;
        self.is_all = false;
        self.unit = if is_box {
            Unit::Column
        } else {
            Unit::Character
        };
        let start = place(at.x, at.y);
        self.start = Some(Rc::clone(&start));
        self.end = None;
        if had_selection {
            (self.told_start, self.told_end) = (self.first(), self.last(content));
            self.was_told = false;
        }
        if let Some(line) = content.buffer().line_at(at.y)
            && line.len() as i32 != at.x
            && line.width(at.x as usize) == 0
        {
            start.set(Point {
                x: at.x + 1,
                y: at.y,
            });
        }
        had_selection
    }

    /// Selects a link's text, from a cell on.
    pub(crate) fn select_link(&mut self, start: Point, length: i32, by_word: bool) {
        self.start = Some(place(start.x, start.y));
        self.length = length;
        self.end = None;
        if by_word {
            self.unit = Unit::Word;
        }
    }

    pub(crate) fn select_word(
        &mut self,
        content: &Content,
        at: Point,
        allows_blank: bool,
        by_word: bool,
    ) {
        if let Some(mut word) = word_at(content, at, allows_blank) {
            let mut row = at.y;
            while word.start < 0 {
                word.start += content.columns() as i32;
                row -= 1;
            }
            self.start = Some(place(word.start, row));
            self.length = word.length;
        }
        self.end = None;
        if by_word {
            self.unit = Unit::Word;
        }
    }

    pub(crate) fn select_line(&mut self, content: &Content, row: i32) {
        let buffer = content.buffer();
        let is_wrapped = |row: i32| buffer.line_at(row).is_some_and(|line| line.is_wrapped);
        let (mut first, mut last) = (row, row);
        while first > 0 && is_wrapped(first) {
            first -= 1;
        }
        while last + 1 < buffer.lines.len() as i32 && is_wrapped(last + 1) {
            last += 1;
        }
        self.unit = Unit::Line;
        self.start = Some(place(0, first));
        self.end = None;
        self.length = (last - first + 1) * content.columns() as i32;
    }

    /// Takes the selection to where the mouse is. `scroll` is above 0 when it is below the terminal and
    /// below 0 when it is above. Returns whether the end moved.
    pub(crate) fn drag(&mut self, content: &Content, at: Point, scroll: i32) -> bool {
        let Some(start) = self.start.as_ref().map(|start| start.get()) else {
            return false;
        };
        let previous = self.end.as_ref().map(|end| end.get());
        let columns = content.columns() as i32;
        self.end = Some(place(at.x, at.y));
        let mut end = at;
        if self.unit == Unit::Line {
            end.x = if at.y < start.y { 0 } else { columns };
        } else if self.unit == Unit::Word
            && let Some(mut word) = word_at(content, at, true)
        {
            while word.start < 0 {
                word.start += columns;
                end.y -= 1;
            }
            if self.is_reversed() {
                end.x = word.start;
            } else {
                while word.start + word.length > columns {
                    word.length -= columns;
                    end.y += 1;
                }
                end.x = word.start + word.length;
            }
        }
        if self.unit != Unit::Column && scroll != 0 {
            end.x = if scroll > 0 { columns } else { 0 };
        }
        let buffer = content.buffer();
        if end.y < buffer.lines.len() as i32
            && end.x < columns
            && buffer
                .line_at(end.y)
                .is_some_and(|line| line.width(end.x as usize) == 0)
        {
            end.x += 1;
        }
        self.end = Some(place(end.x, end.y));
        previous != Some(end)
    }

    /// Takes the end along after the view scrolled under a drag.
    pub(crate) fn follow_scroll(&self, end: &Cell<Point>, content: &Content, scroll: i32) {
        let buffer = content.buffer();
        let mut at = end.get();
        if self.unit != Unit::Column {
            at.x = if scroll > 0 {
                content.columns() as i32
            } else {
                0
            };
        }
        at.y = if scroll > 0 {
            (buffer.display_top + content.rows() as i32 - 1).min(buffer.lines.len() as i32 - 1)
        } else {
            buffer.display_top
        };
        end.set(at);
    }

    /// Where a drag is now. None before the first one, and after its text went out of the history.
    pub(crate) fn dragged_to(&self) -> Option<Place> {
        self.start.as_ref().and(self.end.clone())
    }
}
