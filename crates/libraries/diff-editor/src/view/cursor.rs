//! The cursor and what is selected. Parts of `oneCursor.js`, `cursorMoveOperations.js`, `cursorMoveCommands.js` and
//! `viewController.js`.
//!
//! This is one cursor. [`super::cursors`] has several of them.

use std::borrow::Cow;

use super::characters::first_not_blank;
use super::graphemes::{after, before, column_at, visible_column};
use super::rows::Rows;
use super::text::Text;
use super::words::{
    taken_at, taken_to, word_left, word_part_left, word_part_right, word_right, word_start_left,
};
use super::wrap::Side;
use crate::ranges::{Position, Range};

/// Two places of the text. The cursor is the end that moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub cursor: Position,
}

impl Selection {
    #[must_use]
    pub const fn at(place: Position) -> Self {
        Self {
            anchor: place,
            cursor: place,
        }
    }

    #[must_use]
    pub fn range(self) -> Range {
        Range::new(self.anchor, self.cursor)
    }
}

/// What the selection was started with, and goes on by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Character,
    Word,
    Line,
}

/// What was selected first, and where the cursor is now. In the text, or in rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ends {
    first: Range,
    cursor: Position,
}

impl Ends {
    fn at(place: Position) -> Self {
        Self {
            first: Range::new(place, place),
            cursor: place,
        }
    }

    /// The whole of what was selected first stays selected, whichever way the cursor goes.
    fn selection(self) -> Selection {
        let anchor = if self.first.is_empty() || self.cursor > self.first.start {
            self.first.start
        } else {
            self.first.end
        };
        Selection {
            anchor,
            cursor: self.cursor,
        }
    }

    fn has_selection(self) -> bool {
        !self.first.is_empty() || !self.selection().range().is_empty()
    }

    fn moved(self, selects: bool, cursor: Position) -> Self {
        if selects {
            Self { cursor, ..self }
        } else {
            Self::at(cursor)
        }
    }
}

/// Where a key moves the cursor to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    /// So many rows.
    Up(usize),
    Down(usize),
    WordLeft,
    WordRight,
    /// Like `WordLeft`, and stops at a single sign too.
    WordStartLeft,
    /// By the parts of a name such as `snake_case` or `camelCase`. Keys of a Mac.
    WordPartLeft,
    WordPartRight,
    /// The start of the row or line, or of what is written in it.
    Home,
    End,
    /// The first and the last column of the line, wherever its rows end. Keys of a Mac.
    LineStart,
    LineEnd,
    Top,
    Bottom,
}

/// A press of the mouse button, or a move of the mouse with the button down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// In rows.
    pub place: Position,
    /// The how many-th press it is.
    pub count: usize,
    /// Whether it started on the line numbers.
    pub on_numbers: bool,
    /// Whether it goes on from where the button went down, or from the cursor.
    pub selects: bool,
    /// Whether it is on a text that is not in the file.
    pub on_injected: bool,
}

/// How to show the cursor after a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    No,
    /// Scroll down only.
    Down,
    DownAndAcross,
    /// The first of all cursors.
    First,
    /// The last of all cursors.
    Last,
}

/// The text and its rows, which the cursor moves in.
#[derive(Clone, Copy)]
pub struct Page<'text> {
    pub text: &'text Text,
    pub rows: &'text Rows,
}

impl<'text> Page<'text> {
    /// The characters of a row, with what is written into it.
    pub(super) fn units(self, row: usize) -> Cow<'text, [u16]> {
        let row = self.rows.row(row);
        let line = self.text.line(row.line);
        let breaks = self.rows.breaks_of(row.line);
        breaks.map_or(Cow::Borrowed(line), |breaks| {
            Cow::Owned(breaks.shown_text(line, row.index))
        })
    }

    pub(super) fn last_column(self, row: usize) -> usize {
        self.rows.last_column(self.text, row)
    }

    fn in_row(self, row: usize, column: usize) -> usize {
        let last = self.last_column(row);
        column.min(last).max(self.rows.first_column(row))
    }

    /// The column of a row that is nearest to one with so many columns left of it: `columnFromVisibleColumn`.
    pub(super) fn column_near(self, row: usize, columns: i64) -> usize {
        let column = column_at(&self.units(row), columns, self.text.tab_size()) + 1;
        self.in_row(row, column)
    }

    fn to_rows(self, place: Position) -> Position {
        self.rows.to_rows(self.text, place, Side::Either)
    }

    /// `validateViewPosition`: the place in the rows, or where `expected` is shown when it stands for something else.
    pub(super) fn valid_in_rows(self, place: Position, expected: Position) -> Position {
        let row = place.line.clamp(1, self.rows.count().max(1));
        let place = Position::new(row, self.in_row(row, place.column));
        if self.rows.to_text(self.text, place) == expected {
            place
        } else {
            self.to_rows(expected)
        }
    }

    fn left(self, place: Position) -> Position {
        let place = Position::new(place.line, self.in_row(place.line, place.column));
        let place = self.rows.settled(place, Side::Left);
        if place.column > self.rows.first_column(place.line) {
            let units = self.units(place.line);
            Position::new(place.line, before(&units, place.column - 1) + 1)
        } else if place.line > 1 {
            Position::new(place.line - 1, self.last_column(place.line - 1))
        } else {
            place
        }
    }

    fn right(self, place: Position) -> Position {
        let place = Position::new(place.line, self.in_row(place.line, place.column));
        let mut place = self.rows.settled(place, Side::Right);
        if place.column < self.last_column(place.line) {
            place.column = after(&self.units(place.line), place.column - 1) + 1;
        } else if place.line < self.rows.count() {
            place = Position::new(place.line + 1, self.rows.first_column(place.line + 1));
        }
        self.rows.settled(place, Side::Right)
    }

    /// `vertical`. `goal` is how far right of the place the cursor wants to be. `None` for a row is before the first.
    fn vertical(
        self,
        place: Position,
        goal: i64,
        row: Option<usize>,
        side: Side,
        was_at_edge: bool,
    ) -> (Position, i64) {
        let tab_size = self.text.tab_size();
        let count = self.rows.count();
        let wanted = visible_column(&self.units(place.line), place.column - 1, tab_size) + goal;
        let place = match row.filter(|row| *row >= 1) {
            None => Position::new(1, self.rows.first_column(1)),
            Some(row) if row > count => Position::new(count, self.last_column(count)),
            Some(row) => Position::new(row, self.column_near(row, wanted)),
        };
        let goal = if was_at_edge {
            0
        } else {
            wanted - visible_column(&self.units(place.line), place.column - 1, tab_size)
        };
        let settled = self.rows.settled(place, side);
        (settled, goal + apart(place.column, settled.column))
    }

    fn up(self, place: Position, goal: i64, rows: usize) -> (Position, i64) {
        let was_first = place == Position::new(1, 1);
        self.vertical(
            place,
            goal,
            place.line.checked_sub(rows),
            Side::BeforeInjected,
            was_first,
        )
    }

    fn down(self, place: Position, goal: i64, rows: usize) -> (Position, i64) {
        const TRIES: usize = 10;
        let count = self.rows.count();
        let last = Position::new(count, self.last_column(count));
        let mut tried = 0;
        loop {
            let from = Position::new(place.line + tried, place.column);
            let moved = self.vertical(
                from,
                goal,
                Some(from.line + rows),
                Side::AfterInjected,
                from == last,
            );
            let is_further = self.rows.settled(moved.0, Side::Either).line > place.line;
            tried += 1;
            if is_further || tried > TRIES || place.line + tried >= count {
                return moved;
            }
        }
    }
}

/// How much further right one column is than another.
fn apart(column: usize, other: usize) -> i64 {
    // Both are far below what an `i64` holds.
    let number = |column: usize| i64::try_from(column).unwrap_or(i64::MAX);
    number(column) - number(other)
}

/// Where a row or line starts for the Home key: at its first character that is not blank, or at its first column when
/// the cursor is there already.
fn start_of(units: &[u16], first: usize, column: usize) -> usize {
    let written = first_not_blank(units).map_or(first, |offset| offset + 1);
    if column == written { first } else { written }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    unit: Unit,
    in_text: Ends,
    in_rows: Ends,
    /// How far right of its place the cursor wants to be, for the next move up or down.
    goal: i64,
    /// The same for where the selection starts. It only says whether a press changed anything.
    first_goal: i64,
}

impl Default for Cursor {
    fn default() -> Self {
        let start = Ends::at(Position::new(1, 1));
        Self {
            unit: Unit::Character,
            in_text: start,
            in_rows: start,
            goal: 0,
            first_goal: 0,
        }
    }
}

impl Cursor {
    /// The start of a selection stays as it was when the selection goes on.
    fn going_on_from(self, old: &Self, selects: bool) -> Self {
        let first_goal = if selects {
            old.first_goal
        } else {
            self.first_goal
        };
        Self { first_goal, ..self }
    }

    fn from_text(page: Page, unit: Unit, ends: Ends, goal: i64) -> Self {
        let in_text = Ends {
            first: page.text.valid_range(ends.first),
            cursor: page.text.valid(ends.cursor),
        };
        let first = in_text.first;
        let goal = if in_text.cursor == ends.cursor {
            goal
        } else {
            0
        };
        Self {
            unit,
            in_text,
            in_rows: Ends {
                first: Range::new(page.to_rows(first.start), page.to_rows(first.end)),
                cursor: page.to_rows(in_text.cursor),
            },
            goal,
            first_goal: goal,
        }
    }

    fn from_rows(page: Page, unit: Unit, ends: Ends, goal: i64) -> Self {
        let settled = |place| page.rows.settled(place, Side::Either);
        let cursor = settled(ends.cursor);
        let goal = goal + apart(ends.cursor.column, cursor.column);
        let first = Range::new(settled(ends.first.start), settled(ends.first.end));
        let in_text = Ends {
            first: page
                .text
                .valid_range(page.rows.range_to_text(page.text, first)),
            cursor: page.rows.to_text(page.text, cursor),
        };
        Self {
            unit,
            in_text,
            in_rows: Self::rows_for(page, Ends { first, cursor }, in_text),
            goal,
            first_goal: goal,
        }
    }

    fn rows_for(page: Page, ends: Ends, in_text: Ends) -> Ends {
        Ends {
            first: Range::new(
                page.valid_in_rows(ends.first.start, in_text.first.start),
                page.valid_in_rows(ends.first.end, in_text.first.end),
            ),
            cursor: page.valid_in_rows(ends.cursor, in_text.cursor),
        }
    }

    #[must_use]
    pub fn new(page: Page, selection: Selection) -> Self {
        let Selection { anchor, cursor } = selection;
        let first = Range::new(anchor, anchor);
        Self::from_text(page, Unit::Character, Ends { first, cursor }, 0)
    }

    /// The same for a selection in rows.
    pub(super) fn in_rows(page: Page, selection: Selection) -> Self {
        let Selection { anchor, cursor } = selection;
        let first = Range::new(anchor, anchor);
        Self::from_rows(page, Unit::Character, Ends { first, cursor }, 0)
    }

    /// Where the selection was started and where the cursor is, in rows.
    pub(super) fn ends_in_rows(&self) -> (Position, Position) {
        (self.in_rows.first.start, self.in_rows.cursor)
    }

    /// The same places after the rows have changed.
    #[must_use]
    pub fn placed_again(&self, page: Page) -> Self {
        let settled = |place| page.rows.settled(place, Side::Either);
        let Ends { first, cursor } = self.in_rows;
        let settled_cursor = settled(cursor);
        let ends = Ends {
            first: Range::new(settled(first.start), settled(first.end)),
            cursor: settled_cursor,
        };
        Self {
            in_rows: Self::rows_for(page, ends, self.in_text),
            ..*self
        }
    }

    /// Whether it is where another was, whatever the rows are now: `SingleCursorState.equals`. Monaco tells of a move
    /// only when it is not.
    #[must_use]
    pub fn is_same_in_text(&self, other: &Self) -> bool {
        Self {
            in_rows: other.in_rows,
            ..*self
        } == *other
    }

    #[must_use]
    pub fn selection(&self) -> Selection {
        self.in_text.selection()
    }

    #[must_use]
    pub fn selection_in_rows(&self) -> Selection {
        self.in_rows.selection()
    }

    /// Moves the cursor by a key. With `selects` the selection goes along.
    #[must_use]
    pub fn moved(&self, page: Page, to: Move, selects: bool) -> Self {
        let (rows, text) = (self.in_rows, self.in_text);
        // Without `selects`, an arrow leaves the selection on its side.
        let left_side = (rows.has_selection() && !selects).then(|| rows.selection().range());
        let by_rows = |cursor, goal| {
            let ends = rows.moved(selects, cursor);
            Self::from_rows(page, self.unit_for(selects), ends, goal).going_on_from(self, selects)
        };
        let by_text = |cursor| {
            let ends = text.moved(selects, cursor);
            Self::from_text(page, self.unit_for(selects), ends, 0).going_on_from(self, selects)
        };
        match to {
            Move::Left => {
                let place = left_side.map_or_else(|| page.left(rows.cursor), |range| range.start);
                by_rows(place, 0)
            }
            Move::Right => {
                let place = left_side.map_or_else(|| page.right(rows.cursor), |range| range.end);
                by_rows(place, 0)
            }
            Move::Up(count) => {
                let from = left_side.map_or(rows.cursor, |range| range.start);
                let (place, goal) = page.up(from, self.goal, count);
                by_rows(place, goal)
            }
            Move::Down(count) => {
                let from = left_side.map_or(rows.cursor, |range| range.end);
                let (place, goal) = page.down(from, self.goal, count);
                by_rows(place, goal)
            }
            Move::WordLeft
            | Move::WordRight
            | Move::WordStartLeft
            | Move::WordPartLeft
            | Move::WordPartRight => {
                let jump = match to {
                    Move::WordLeft => word_left,
                    Move::WordStartLeft => word_start_left,
                    Move::WordPartLeft => word_part_left,
                    Move::WordPartRight => word_part_right,
                    _ => word_right,
                };
                let cursor = jump(page.text, text.cursor);
                let anchor = if selects {
                    self.selection().anchor
                } else {
                    cursor
                };
                Self::new(page, Selection { anchor, cursor })
            }
            Move::Home => {
                let Position { line: row, column } = rows.cursor;
                let units = page.units(row);
                let is_at_start =
                    first_not_blank(&units).is_some_and(|offset| offset + 1 == column);
                if column != text.cursor.column && !is_at_start {
                    let start = start_of(&units, page.rows.first_column(row), column);
                    return by_rows(Position::new(row, start), 0);
                }
                let Position { line, column } = text.cursor;
                by_text(Position::new(
                    line,
                    start_of(page.text.line(line), 1, column),
                ))
            }
            Move::End => {
                let Position { line: row, column } = rows.cursor;
                let last = page.last_column(row);
                let line = text.cursor.line;
                let last_in_text = page.text.last_column(line);
                // At the end of the row, or in the last row of the line.
                if column == last || last - column == last_in_text - text.cursor.column {
                    by_text(Position::new(line, last_in_text))
                } else {
                    by_rows(Position::new(row, last), 0)
                }
            }
            Move::LineStart => by_text(Position::new(text.cursor.line, 1)),
            Move::LineEnd => {
                let line = text.cursor.line;
                by_text(Position::new(line, page.text.last_column(line)))
            }
            Move::Top => by_text(Position::new(1, 1)),
            Move::Bottom => by_text(page.text.end()),
        }
    }

    fn unit_for(&self, selects: bool) -> Unit {
        if selects { self.unit } else { Unit::Character }
    }

    /// Selects the whole text.
    #[must_use]
    pub fn all(page: Page) -> Self {
        let anchor = Position::new(1, 1);
        let cursor = page.text.end();
        Self::new(page, Selection { anchor, cursor })
    }

    /// Selects the lines of the selection, and one more each time: `expandLineSelection`.
    #[must_use]
    pub fn with_next_line(&self, page: Page) -> Self {
        let Range { start, end } = self.selection().range();
        let cursor = if end.line == page.text.count() {
            page.text.end()
        } else {
            Position::new(end.line + 1, 1)
        };
        let anchor = Position::new(start.line, 1);
        Self::new(page, Selection { anchor, cursor })
    }

    /// Lets go of what is selected. The cursor stays.
    #[must_use]
    pub fn let_go(&self, page: Page) -> Self {
        if self.in_text.has_selection() {
            Self::from_rows(page, Unit::Character, Ends::at(self.in_rows.cursor), 0)
        } else {
            *self
        }
    }

    /// Takes a press of the mouse: `dispatchMouse`. `block` finds the text between the brackets or quotes at a place.
    #[must_use]
    pub fn pressed(
        &self,
        page: Page,
        press: Press,
        block: impl FnOnce(Position) -> Option<Selection>,
    ) -> (Self, Shown) {
        let mut place = press.place;
        place.column = place.column.max(page.rows.first_column(place.line));
        let in_text = page.rows.to_text(page.text, place);
        let (cursor, shown) = match press.count {
            _ if press.on_numbers => (
                self.with_line(page, in_text, place, press.selects),
                Shown::Down,
            ),
            4.. => (Self::all(page), Shown::No),
            3 => (
                self.with_line(page, in_text, place, press.selects),
                Shown::Down,
            ),
            2 if press.on_injected => (*self, Shown::No),
            2 if press.selects => (self.with_words_to(page, in_text), Shown::DownAndAcross),
            2 => {
                if let Some(selection) = block(in_text) {
                    return (Self::new(page, selection), Shown::No);
                }
                (Self::with_word(page, in_text), Shown::DownAndAcross)
            }
            _ => {
                let moved = self.moved_to(page, in_text, place, press.selects);
                let shown = if moved == *self {
                    Shown::No
                } else {
                    Shown::DownAndAcross
                };
                (moved, shown)
            }
        };
        (cursor, shown)
    }

    fn with_word(page: Page, in_text: Position) -> Self {
        let first = taken_at(page.text, in_text);
        let ends = Ends {
            first,
            cursor: first.end,
        };
        Self::from_text(page, Unit::Word, ends, 0)
    }

    /// Goes to a place in the rows.
    pub(super) fn moved_to_place(&self, page: Page, place: Position, selects: bool) -> Self {
        self.moved_to(page, page.rows.to_text(page.text, place), place, selects)
    }

    /// Selects the line at a place in the rows, or goes on to it by lines.
    pub(super) fn with_line_at(&self, page: Page, place: Position, selects: bool) -> Self {
        self.with_line(page, page.rows.to_text(page.text, place), place, selects)
    }

    /// Selects the word at a place in the rows, or goes on to it when something is selected.
    pub(super) fn with_word_at(&self, page: Page, place: Position) -> Self {
        let in_text = page.rows.to_text(page.text, place);
        if self.in_text.has_selection() {
            self.with_words_to(page, in_text)
        } else {
            Self::with_word(page, in_text)
        }
    }

    /// Goes to a place. A selection goes on by what it was started with.
    fn moved_to(&self, page: Page, in_text: Position, place: Position, selects: bool) -> Self {
        match self.unit {
            Unit::Word if selects => self.with_words_to(page, in_text),
            Unit::Line if selects => self.with_line(page, in_text, place, true),
            _ => {
                let place = page.valid_in_rows(place, in_text);
                let ends = self.in_rows.moved(selects, place);
                Self::from_rows(page, self.unit_for(selects), ends, 0).going_on_from(self, selects)
            }
        }
    }

    fn with_words_to(&self, page: Page, in_text: Position) -> Self {
        let cursor = taken_to(page.text, self.in_text.first, in_text);
        Self::from_text(page, self.unit, self.in_text.moved(true, cursor), 0)
            .going_on_from(self, true)
    }

    /// Selects a line, or goes on by lines.
    fn with_line(&self, page: Page, in_text: Position, place: Position, selects: bool) -> Self {
        let Position { line, .. } = in_text;
        if !selects {
            let end = if line < page.text.count() {
                Position::new(line + 1, 1)
            } else {
                page.text.end()
            };
            let ends = Ends {
                first: Range::new(Position::new(line, 1), end),
                cursor: end,
            };
            return Self::from_text(page, Unit::Line, ends, 0);
        }
        let place = page.valid_in_rows(place, in_text);
        let first = self.in_text.first;
        if line == first.start.line {
            let ends = self.in_text.moved(true, first.end);
            return Self::from_text(page, self.unit, ends, 0).going_on_from(self, true);
        }
        let count = page.rows.count();
        let cursor = if line < first.start.line {
            Position::new(place.line, 1)
        } else if place.line < count {
            Position::new(place.line + 1, 1)
        } else {
            Position::new(count, page.last_column(count))
        };
        Self::from_rows(page, self.unit, self.in_rows.moved(true, cursor), 0)
            .going_on_from(self, true)
    }
}
