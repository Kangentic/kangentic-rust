//! Which lines of a text are shown, and in how many rows. A row is one shown line, counted from 1. A port of
//! `viewModelLines.js`.

use super::text::Text;
use super::wrap::{Breaks, ShownLine, ShownPlace, Side};
use crate::ranges::{LineRange, Position, Range};
use crate::tokens::TokenStyle;

/// Where a row comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The line of the text, counted from 1.
    pub line: usize,
    /// Which of the line's rows it is, counted from 0.
    pub index: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    /// How each line is broken. `None` is for a line in one row that is shown as it is.
    breaks: Vec<Option<Breaks>>,
    is_hidden: Vec<bool>,
    hidden: Vec<LineRange>,
    /// How many rows come before each line, and before the end.
    before: Vec<usize>,
}

impl Rows {
    #[must_use]
    pub fn new(breaks: Vec<Option<Breaks>>) -> Self {
        let mut rows = Self {
            is_hidden: vec![false; breaks.len()],
            breaks,
            hidden: Vec::new(),
            before: Vec::new(),
        };
        rows.count_again();
        rows
    }

    /// Breaks the lines in another way. The same ones stay hidden.
    pub fn wrap(&mut self, breaks: Vec<Option<Breaks>>) {
        self.is_hidden.resize(breaks.len(), false);
        self.breaks = breaks;
        self.count_again();
    }

    /// Breaks one line in another way. Says whether that changed the number of its rows.
    pub fn wrap_line(&mut self, line: usize, breaks: Option<Breaks>) -> bool {
        let count = self.rows_of(line);
        if let Some(place) = self.breaks.get_mut(line.wrapping_sub(1)) {
            *place = breaks;
        }
        let is_changed = self.rows_of(line) != count;
        if is_changed {
            self.count_again();
        }
        is_changed
    }

    /// Hides these lines and shows all others. Says whether that changed anything.
    pub fn hide(&mut self, ranges: &[LineRange]) -> bool {
        let ranges = joined(ranges);
        if ranges == self.hidden {
            return false;
        }
        self.is_hidden.fill(false);
        for range in &ranges {
            let end = range.end.min(self.is_hidden.len() + 1);
            self.is_hidden[range.start - 1..end - 1].fill(true);
        }
        self.hidden = ranges;
        if self.is_hidden.iter().all(|is_hidden| *is_hidden) {
            // Everything cannot be hidden, so nothing is.
            self.is_hidden.fill(false);
            self.hidden.clear();
        }
        self.count_again();
        true
    }

    fn count_again(&mut self) {
        let mut count = 0;
        self.before.clear();
        self.before.push(0);
        for (breaks, is_hidden) in self.breaks.iter().zip(&self.is_hidden) {
            if !is_hidden {
                count += breaks.as_ref().map_or(1, Breaks::count);
            }
            self.before.push(count);
        }
    }

    /// The lines that are hidden, those that touch as one.
    #[must_use]
    pub fn hidden(&self) -> &[LineRange] {
        &self.hidden
    }

    /// How many rows there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.before.last().copied().unwrap_or(0)
    }

    #[must_use]
    pub fn is_shown(&self, line: usize) -> bool {
        line.checked_sub(1)
            .and_then(|index| self.is_hidden.get(index))
            .is_some_and(|is_hidden| !is_hidden)
    }

    /// How many rows a line has. A line that is not in the text has one.
    #[must_use]
    pub fn rows_of(&self, line: usize) -> usize {
        if self.is_shown(line) {
            self.breaks_of(line).map_or(1, Breaks::count)
        } else {
            usize::from(line < 1 || line > self.breaks.len())
        }
    }

    #[must_use]
    pub fn breaks_of(&self, line: usize) -> Option<&Breaks> {
        self.breaks.get(line.checked_sub(1)?)?.as_ref()
    }

    /// The line a row belongs to. A row that is not there stands for the nearest one.
    #[must_use]
    pub fn row(&self, row: usize) -> Row {
        let row = row.clamp(1, self.count().max(1)) - 1;
        // The last line with no more rows than that before it, which passes over the hidden ones.
        let line = self.before.partition_point(|before| *before <= row);
        Row {
            line,
            index: row - self.before.get(line.wrapping_sub(1)).copied().unwrap_or(0),
        }
    }

    /// The first row of a shown line, or the one it would have.
    #[must_use]
    pub fn first_row(&self, line: usize) -> usize {
        1 + self
            .before
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or(0)
    }

    /// The first column of a row that is the text's own.
    #[must_use]
    pub fn first_column(&self, row: usize) -> usize {
        let Row { line, index } = self.row(row);
        self.breaks_of(line)
            .map_or(1, |breaks| breaks.first_offset(index) + 1)
    }

    /// The column after the last character of a row.
    #[must_use]
    pub fn last_column(&self, text: &Text, row: usize) -> usize {
        let Row { line, index } = self.row(row);
        self.breaks_of(line)
            .map_or_else(|| text.last_column(line), |breaks| breaks.length(index) + 1)
    }

    /// Which place of the text a place in a row is: `convertViewPositionToModelPosition`.
    #[must_use]
    pub fn to_text(&self, text: &Text, place: Position) -> Position {
        let Row { line, index } = self.row(place.line);
        let column = self.breaks_of(line).map_or(place.column, |breaks| {
            let offset = place.column.saturating_sub(1);
            breaks.to_line(ShownPlace { index, offset }) + 1
        });
        text.valid(Position::new(line, column))
    }

    #[must_use]
    pub fn range_to_text(&self, text: &Text, range: Range) -> Range {
        Range::new(
            self.to_text(text, range.start),
            self.to_text(text, range.end),
        )
    }

    /// Where a place of the text is shown, or `None` when it is hidden and nothing before it is shown. A hidden place
    /// stands for the end of the last line shown before it.
    #[must_use]
    pub fn find(&self, text: &Text, place: Position, side: Side) -> Option<Position> {
        let place = text.valid(place);
        let line = (1..=place.line).rev().find(|line| self.is_shown(*line))?;
        let column = if line == place.line {
            place.column
        } else {
            text.last_column(line)
        };
        let first = self.first_row(line);
        Some(
            self.breaks_of(line)
                .map_or(Position::new(first, column), |breaks| {
                    let ShownPlace { index, offset } = breaks.to_shown(column - 1, side);
                    Position::new(first + index, offset + 1)
                }),
        )
    }

    /// Where a place of the text is shown: `convertModelPositionToViewPosition`.
    #[must_use]
    pub fn to_rows(&self, text: &Text, place: Position, side: Side) -> Position {
        self.find(text, place, side).unwrap_or(Position::new(1, 1))
    }

    /// `convertModelRangeToViewRange`. `side` is for an empty range.
    #[must_use]
    pub fn range_to_rows(&self, text: &Text, range: Range, side: Side) -> Range {
        if range.is_empty() {
            let place = self.to_rows(text, range.start, side);
            return Range::new(place, place);
        }
        Range::new(
            self.to_rows(text, range.start, Side::Right),
            self.to_rows(text, range.end, Side::Left),
        )
    }

    /// Moves a place in a row out of a text that is not in the file, and to one side of a break: `normalizePosition`.
    #[must_use]
    pub fn settled(&self, place: Position, side: Side) -> Position {
        let Row { line, index } = self.row(place.line);
        self.breaks_of(line).map_or(place, |breaks| {
            let offset = place.column - 1;
            let settled = breaks.settled(ShownPlace { index, offset }, side);
            Position::new(place.line - index + settled.index, settled.offset + 1)
        })
    }

    /// Whether a place in a row is on text that is not in the file.
    #[must_use]
    pub fn is_injected(&self, place: Position) -> bool {
        let Row { line, index } = self.row(place.line);
        self.breaks_of(line).is_some_and(|breaks| {
            breaks.is_injected(ShownPlace {
                index,
                offset: place.column - 1,
            })
        })
    }

    /// What a row shows. `tokens` are those of its whole line.
    #[must_use]
    pub fn shown_line(&self, text: &Text, row: Row, tokens: &[(usize, TokenStyle)]) -> ShownLine {
        let units = text.line(row.line);
        self.breaks_of(row.line).map_or_else(
            || ShownLine {
                text: units.to_vec(),
                tokens: tokens.to_vec(),
                first_column: 1,
                start_visible_column: 0.0,
                goes_on: false,
                decorations: Vec::new(),
            },
            |breaks| breaks.shown_line(units, tokens, row.index),
        )
    }
}

/// `normalizeLineRanges`: sorted, and those that overlap or touch as one.
fn joined(ranges: &[LineRange]) -> Vec<LineRange> {
    let mut sorted: Vec<LineRange> = ranges
        .iter()
        .filter(|range| !range.is_empty())
        .copied()
        .collect();
    sorted.sort_by_key(|range| (range.start, range.end));
    let mut joined: Vec<LineRange> = Vec::with_capacity(sorted.len());
    for range in sorted {
        match joined.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}
