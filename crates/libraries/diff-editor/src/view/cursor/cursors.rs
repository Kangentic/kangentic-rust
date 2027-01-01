//! Several cursors in one text, and a block of columns selected with them. Parts of `cursorCollection.js`, `cursor.js`,
//! `cursorColumnSelection.js`, `coreCommands.js` and `viewController.js`.
//!
//! Most of the time there is one. Then the list of the others is empty and costs nothing.

use super::{Cursor, Move, Page, Press, Selection, Shown};
use crate::ranges::{Position, Range};
use crate::view::text::graphemes::visible_column;

/// `multiCursorLimit`
const MOST: usize = 10_000;

/// Two corners of a block of columns: a row, and how many columns are left of it. That can be more than a row has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    from: (usize, i64),
    to: (usize, i64),
}

/// How a key makes a block of columns larger or smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    Left,
    Right,
    /// So many rows.
    Up(usize),
    Down(usize),
}

/// What else counts for a press of the mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// The middle button is down. It selects a block of columns, but not on Linux, where it pastes.
    pub middle: bool,
    pub alt: bool,
    pub shift: bool,
    /// Ctrl or the command key.
    pub other: bool,
    /// How many columns are left of the mouse, wherever the row ends.
    pub columns: i64,
}

/// All cursors of a text. The first is the main one, which all that knows of one cursor asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursors {
    main: Cursor,
    others: Vec<Cursor>,
    /// The one that was added last, which goes along with the mouse.
    last: usize,
    block: Option<Block>,
}

impl Cursors {
    #[must_use]
    pub fn one(main: Cursor) -> Self {
        Self {
            main,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn main(&self) -> &Cursor {
        &self.main
    }

    #[must_use]
    pub fn count(&self) -> usize {
        1 + self.others.len()
    }

    #[must_use]
    pub fn has_several(&self) -> bool {
        !self.others.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Cursor> {
        std::iter::once(&self.main).chain(&self.others)
    }

    pub fn selections(&self) -> impl Iterator<Item = Selection> {
        self.iter().map(Cursor::selection)
    }

    /// Whether all are where others were, whatever the rows are now. Monaco tells of a move only when they are not.
    #[must_use]
    pub fn are_same_in_text(&self, other: &Self) -> bool {
        self.count() == other.count()
            && self
                .iter()
                .zip(other.iter())
                .all(|(own, other)| own.is_same_in_text(other))
    }

    /// What a screen reader is told of cursors that were not there before: `announceCursorChange`.
    #[must_use]
    pub fn added_since(&self, before: &Self) -> Option<String> {
        let new = self
            .iter()
            .filter(|cursor| !before.iter().any(|old| old == *cursor));
        let places: Vec<String> = new
            .map(|cursor| {
                let place = cursor.selection_in_rows().cursor;
                format!("line {} column {}", place.line, place.column)
            })
            .collect();
        let name = match places.len() {
            0 => return None,
            1 => "Cursor added",
            _ => "Cursors added",
        };
        Some(format!("{name}: {}", places.join(", ")))
    }

    /// Puts cursors in the place of these: `setStates`. Those that touch become one.
    fn with(&self, page: Page, states: impl IntoIterator<Item = Cursor>) -> Self {
        let mut states = states.into_iter().take(MOST);
        let main = states.next().unwrap_or(self.main);
        let others: Vec<Cursor> = states.collect();
        let last = if others.len() > self.others.len() {
            others.len()
        } else {
            self.last.min(others.len())
        };
        let mut new = Self {
            main,
            others,
            last,
            block: None,
        };
        if new.has_several() {
            new.join(page);
        }
        new
    }

    /// Makes one of those that touch: `normalize`.
    fn join(&mut self, page: Page) {
        struct Placed {
            index: usize,
            selection: Selection,
        }
        let goes_down = |selection: Selection| selection.anchor == selection.range().start;
        let mut cursors: Vec<Option<Cursor>> = self.iter().copied().map(Some).collect();
        let selections = self.selections().enumerate();
        let mut sorted: Vec<Placed> = selections
            .map(|(index, selection)| Placed { index, selection })
            .collect();
        sorted.sort_by_key(|placed| {
            let range = placed.selection.range();
            (range.start, range.end)
        });
        let mut joined: Vec<Placed> = Vec::with_capacity(sorted.len());
        for next in sorted {
            let Some(current) = joined.last_mut() else {
                joined.push(next);
                continue;
            };
            let (range, next_range) = (current.selection.range(), next.selection.range());
            // Two that both have something selected may touch.
            let is_joined = if range.is_empty() || next_range.is_empty() {
                next_range.start <= range.end
            } else {
                next_range.start < range.end
            };
            if !is_joined {
                joined.push(next);
                continue;
            }
            // The older one stays.
            let current_stays = current.index < next.index;
            let (winner, loser) = if current_stays {
                (&*current, &next)
            } else {
                (&next, &*current)
            };
            let (index, gone) = (winner.index, loser.index);
            let mut selection = winner.selection;
            if winner.selection != loser.selection {
                let all = Range::new(
                    range.start.min(next_range.start),
                    range.end.max(next_range.end),
                );
                // Except that the one added last says which end the cursor is at.
                let model = if gone == self.last {
                    self.last = index;
                    loser.selection
                } else {
                    winner.selection
                };
                let (anchor, cursor) = if goes_down(model) {
                    (all.start, all.end)
                } else {
                    (all.end, all.start)
                };
                selection = Selection { anchor, cursor };
                cursors[index] = Some(Cursor::new(page, selection));
            }
            cursors[gone] = None;
            if gone == self.last {
                self.last = cursors[..gone]
                    .iter()
                    .rposition(Option::is_some)
                    .unwrap_or(0);
            }
            *current = Placed { index, selection };
        }
        self.last = cursors[..self.last].iter().flatten().count();
        let mut left = cursors.into_iter().flatten();
        self.main = left.next().unwrap_or(self.main);
        self.others = left.collect();
    }

    /// Selects these, the first one as the main one. Nothing changes without any.
    #[must_use]
    pub fn selected(&self, page: Page, selections: impl IntoIterator<Item = Selection>) -> Self {
        let mut selections = selections.into_iter().peekable();
        if selections.peek().is_none() {
            return self.clone();
        }
        self.with(
            page,
            selections.map(|selection| Cursor::new(page, selection)),
        )
    }

    /// The same places after the rows have changed.
    #[must_use]
    pub fn placed_again(&self, page: Page) -> Self {
        self.each(page, |cursor| cursor.placed_again(page))
    }

    fn each(&self, page: Page, change: impl Fn(&Cursor) -> Cursor) -> Self {
        if self.has_several() {
            self.with(page, self.iter().map(change))
        } else {
            Self::one(change(&self.main))
        }
    }

    /// Moves all by a key. With `selects` the selections go along.
    #[must_use]
    pub fn moved(&self, page: Page, to: Move, selects: bool) -> Self {
        // Several would not stay below each other when only some of them jump over a sign.
        let to = if to == Move::WordLeft && self.has_several() {
            Move::WordStartLeft
        } else {
            to
        };
        self.each(page, |cursor| cursor.moved(page, to, selects))
    }

    #[must_use]
    pub fn with_next_lines(&self, page: Page) -> Self {
        self.each(page, |cursor| cursor.with_next_line(page))
    }

    /// Lets go of what the main one has selected. The others go.
    #[must_use]
    pub fn let_go(&self, page: Page) -> Self {
        Self::one(self.main.let_go(page))
    }

    #[must_use]
    pub fn only_main(&self) -> Self {
        Self::one(self.main)
    }

    /// A cursor at the end of each selected line: `InsertCursorAtEndOfEachLineSelected`.
    #[must_use]
    pub fn at_line_ends(&self, page: Page) -> Self {
        let ends = self.selections().flat_map(|selection| {
            let Range { start, end } = selection.range();
            let lines = if selection.range().is_empty() {
                0..0
            } else {
                start.line..end.line
            };
            let last = (start != end && end.column > 1).then_some(end);
            let ends = lines.map(move |line| Position::new(line, page.text.last_column(line)));
            ends.chain(last).map(Selection::at)
        });
        self.selected(page, ends.collect::<Vec<_>>())
    }

    /// The first and the last of the places of all, in rows.
    #[must_use]
    pub fn outermost_in_rows(&self) -> (Position, Position) {
        let mut places = self.iter().map(|cursor| cursor.selection_in_rows().cursor);
        let first = places.next().unwrap_or(Position::new(1, 1));
        places.fold((first, first), |(first, last), place| {
            (first.min(place), last.max(place))
        })
    }

    // A block of columns

    /// The block that is selected, or the one that the main cursor stands for.
    fn block(&self, page: Page) -> Block {
        self.block.unwrap_or_else(|| {
            let corner = |place: Position| (place.line, page.columns_left_of(place));
            let (first, cursor) = self.main.ends_in_rows();
            Block {
                from: corner(first),
                to: corner(cursor),
            }
        })
    }

    /// Makes the block larger or smaller by a key. Says where to scroll to.
    #[must_use]
    pub fn stretched(&self, page: Page, how: Stretch) -> (Self, Shown) {
        let Block { from, to } = self.block(page);
        let (row, column) = to;
        let to = match how {
            Stretch::Left => (row, (column - 1).max(0)),
            Stretch::Right => {
                let rows = from.0.min(row)..=from.0.max(row);
                let ends =
                    rows.map(|row| page.columns_left_of(Position::new(row, page.last_column(row))));
                let is_within = ends.max().is_some_and(|widest| column < widest);
                (row, column + i64::from(is_within))
            }
            Stretch::Up(count) => (row.saturating_sub(count).max(1), column),
            Stretch::Down(count) => ((row + count).min(page.rows.count()), column),
        };
        self.with_block(page, Block { from, to })
    }

    /// `columnSelect`
    fn with_block(&self, page: Page, block: Block) -> (Self, Shown) {
        let Block { from, to } = block;
        let goes_up = from.0 > to.0;
        let row = |index: usize| {
            if goes_up {
                from.0 - index
            } else {
                from.0 + index
            }
        };
        let rows = (0..=from.0.abs_diff(to.0)).map(row);
        let piece = |row: usize| {
            let at = |columns: i64| Position::new(row, page.column_near(row, columns));
            let (anchor, cursor) = (at(from.1), at(to.1));
            let (start, end) = (page.columns_left_of(anchor), page.columns_left_of(cursor));
            // A row that ends before the block has no part in it.
            let is_short = match from.1.cmp(&to.1) {
                std::cmp::Ordering::Less => start > to.1 || end < from.1,
                std::cmp::Ordering::Greater => end > from.1 || start < to.1,
                std::cmp::Ordering::Equal => false,
            };
            (!is_short).then(|| Cursor::in_rows(page, Selection { anchor, cursor }))
        };
        let mut pieces: Vec<Cursor> = rows.clone().filter_map(piece).take(MOST).collect();
        if pieces.is_empty() {
            let end = |row: usize| Selection::at(Position::new(row, page.last_column(row)));
            pieces = rows
                .take(MOST)
                .map(|row| Cursor::in_rows(page, end(row)))
                .collect();
        }
        let mut new = self.with(page, pieces);
        new.block = Some(block);
        (new, if goes_up { Shown::First } else { Shown::Last })
    }

    fn with_block_to(
        &self,
        page: Page,
        place: Position,
        held: Held,
        goes_on: bool,
    ) -> (Self, Shown) {
        let in_text = page.rows.to_text(page.text, place);
        let row = page.valid_in_rows(place, in_text).line;
        let to = (row, held.columns);
        let from = if goes_on { self.block(page).from } else { to };
        self.with_block(page, Block { from, to })
    }

    // The mouse

    /// Takes a press of the mouse: `dispatchMouse`. `block` finds the text between the brackets or quotes at a place.
    #[must_use]
    pub fn pressed(
        &self,
        page: Page,
        press: Press,
        held: Held,
        block: impl FnOnce(Position) -> Option<Selection>,
    ) -> (Self, Shown) {
        let mut place = press.place;
        place.column = place.column.max(page.rows.first_column(place.line));
        if held.middle {
            return self.with_block_to(page, place, held, press.selects);
        }
        let by_line = press.on_numbers || press.count == 3;
        if press.count == 2 && !press.on_numbers && press.on_injected {
            return (self.clone(), Shown::No);
        }
        if !held.alt || (press.count >= 4 && !press.on_numbers) {
            let (cursor, shown) = self.main.pressed(page, press, block);
            // The one press that shows the cursor only when something changed.
            let is_plain = !by_line && press.count <= 1;
            let shown = if is_plain && self.has_several() {
                Shown::DownAndAcross
            } else {
                shown
            };
            return (Self::one(cursor), shown);
        }
        let last = self.iter().nth(self.last).unwrap_or(&self.main);
        let new = if press.on_numbers && !press.selects {
            self.toggled(page, place, true)
        } else if by_line {
            // On the numbers it takes one line at a time, however far the mouse goes. Kept.
            let selects = press.selects && !press.on_numbers;
            self.with_last(page, last.with_line_at(page, place, selects))
        } else if press.count == 2 {
            self.with_last(page, last.with_word_at(page, place))
        } else if held.other {
            return (self.clone(), Shown::No);
        } else if held.shift {
            return self.with_block_to(page, place, held, true);
        } else if press.selects {
            self.with_last(page, last.moved_to_place(page, place, true))
        } else {
            self.toggled(page, place, false)
        };
        (new, Shown::No)
    }

    fn with_last(&self, page: Page, cursor: Cursor) -> Self {
        let last = self.last;
        let cursors = self.iter().enumerate();
        self.with(
            page,
            cursors.map(|(index, old)| if index == last { cursor } else { *old }),
        )
    }

    /// Adds a cursor, or takes away the one that is there: `CreateCursor`.
    fn toggled(&self, page: Page, place: Position, takes_line: bool) -> Self {
        let new = if takes_line {
            self.main.with_line_at(page, place, false)
        } else {
            self.main.moved_to_place(page, place, false)
        };
        let is_in = |cursor: &Cursor| {
            // A line is looked for in the text, and a place in the rows.
            let (selection, place) = if takes_line {
                (cursor.selection(), new.selection().cursor)
            } else {
                (cursor.selection_in_rows(), new.selection_in_rows().cursor)
            };
            let Range { start, end } = selection.range();
            start <= place && place <= end
        };
        let there = self.iter().position(is_in).filter(|_| self.has_several());
        if let Some(there) = there {
            let cursors = self.iter().enumerate();
            let left = cursors.filter(|(index, _)| *index != there);
            return self.with(page, left.map(|(_, cursor)| *cursor));
        }
        self.with(page, self.iter().copied().chain([new]))
    }
}

impl Page<'_> {
    /// How many columns are left of a place in a row.
    pub(in crate::view) fn columns_left_of(self, place: Position) -> i64 {
        visible_column(
            &self.units(place.line),
            place.column - 1,
            self.text.tab_size(),
        )
    }
}
