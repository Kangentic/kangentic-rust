//! Where words start and end. A port of `cursorWordOperations.js`, for the standard word separators.

use super::characters::is_blank;
use super::text::Text;
use crate::ranges::{Position, Range};

/// `USUAL_WORD_SEPARATORS`
const SEPARATORS: &str = "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Regular,
    Blank,
    Separator,
}

impl Class {
    fn of(unit: u16) -> Self {
        if is_blank(unit) {
            Self::Blank
        } else if u8::try_from(unit).is_ok_and(|byte| SEPARATORS.as_bytes().contains(&byte)) {
            Self::Separator
        } else {
            Self::Regular
        }
    }
}

/// Whether no word goes on over a character.
pub(super) fn is_separator(unit: u16) -> bool {
    Class::of(unit) != Class::Regular
}

/// Characters of one class next to each other, as offsets in a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word {
    start: usize,
    end: usize,
    is_separator: bool,
    /// The class of what is next to it, on the side the search went to.
    next: Class,
}

impl Word {
    /// One separator with a word next to it, which the cursor jumps over.
    fn is_skipped(&self) -> bool {
        self.is_separator && self.end - self.start == 1 && self.next == Class::Regular
    }

    fn touches(&self, offset: usize) -> bool {
        self.start <= offset && offset <= self.end
    }

    /// Whether a double click at `offset` takes it. The end of separators does not count.
    fn is_taken(&self, offset: usize) -> bool {
        self.touches(offset) && (!self.is_separator || offset < self.end)
    }

    fn is_around(&self, offset: usize) -> bool {
        !self.is_separator && self.start < offset && offset < self.end
    }
}

/// The word that ends at or after `offset`, and starts before it.
fn before(line: &[u16], offset: usize) -> Option<Word> {
    let last = line[..offset]
        .iter()
        .rposition(|unit| Class::of(*unit) != Class::Blank)?;
    Some(around(line, last, |start, _| {
        start.checked_sub(1).map(|index| line[index])
    }))
}

/// The word that starts at or before `offset`, and ends after it.
fn after(line: &[u16], offset: usize) -> Option<Word> {
    let first = line[offset..]
        .iter()
        .position(|unit| Class::of(*unit) != Class::Blank)?;
    Some(around(line, offset + first, |_, end| line.get(end).copied()))
}

fn around(line: &[u16], at: usize, next: impl FnOnce(usize, usize) -> Option<u16>) -> Word {
    let class = Class::of(line[at]);
    let is_other = |unit: &u16| Class::of(*unit) != class;
    let start = line[..at].iter().rposition(is_other).map_or(0, |index| index + 1);
    let end = line[at..]
        .iter()
        .position(is_other)
        .map_or(line.len(), |index| at + index);
    Word {
        start,
        end,
        is_separator: class == Class::Separator,
        next: next(start, end).map_or(Class::Blank, Class::of),
    }
}

/// Where the last word before a place starts: `moveWordLeft` with `WordStartFast`.
#[must_use]
pub fn word_left(text: &Text, place: Position) -> Position {
    let mut place = place;
    if place.column == 1 && place.line > 1 {
        place = Position::new(place.line - 1, text.last_column(place.line - 1));
    }
    let line = text.line(place.line);
    let mut word = before(line, place.column - 1);
    if let Some(separator) = word.filter(Word::is_skipped) {
        word = before(line, separator.start);
    }
    Position::new(place.line, word.map_or(1, |word| word.start + 1))
}

/// Where the next word after a place ends: `moveWordRight` with `WordEnd`.
#[must_use]
pub fn word_right(text: &Text, place: Position) -> Position {
    let mut place = place;
    if place.column == text.last_column(place.line) && place.line < text.count() {
        place = Position::new(place.line + 1, 1);
    }
    let line = text.line(place.line);
    let mut word = after(line, place.column - 1);
    if let Some(separator) = word.filter(Word::is_skipped) {
        word = after(line, separator.end);
    }
    let end = word.map_or(line.len(), |word| word.end);
    Position::new(place.line, end + 1)
}

/// The word at a place, without separators: `getWordAtPosition`.
#[must_use]
pub fn word_at(text: &Text, place: Position) -> Option<Range> {
    let line = text.line(place.line);
    let offset = place.column - 1;
    let word = [before(line, offset), after(line, offset)]
        .into_iter()
        .flatten()
        .find(|word| !word.is_separator && word.touches(offset))?;
    Some(range_of(place.line, word.start, word.end))
}

fn range_of(line: usize, start: usize, end: usize) -> Range {
    Range::new(Position::new(line, start + 1), Position::new(line, end + 1))
}

/// What a double click takes: a word, a run of separators, or the blanks between them.
#[must_use]
pub(super) fn taken_at(text: &Text, place: Position) -> Range {
    let line = text.line(place.line);
    let offset = place.column - 1;
    let (left, right) = (before(line, offset), after(line, offset));
    let taken = [left, right]
        .into_iter()
        .flatten()
        .find(|word| word.is_taken(offset));
    let (start, end) = taken.map_or_else(
        || {
            (
                left.map_or(0, |word| word.end),
                right.map_or(line.len(), |word| word.start),
            )
        },
        |word| (word.start, word.end),
    );
    range_of(place.line, start, end)
}

/// Where the cursor goes when words are selected on from `first` to a place.
#[must_use]
pub(super) fn taken_to(text: &Text, first: Range, place: Position) -> Position {
    let line = text.line(place.line);
    let offset = place.column - 1;
    let word = [before(line, offset), after(line, offset)]
        .into_iter()
        .flatten()
        .find(|word| word.is_around(offset));
    let (start, end) = word.map_or((offset, offset), |word| (word.start, word.end));
    let at = |column: usize| Position::new(place.line, column);
    if first.contains(place) {
        return at(first.end.column);
    }
    if place <= first.start {
        let start = at(start + 1);
        return if first.contains(start) {
            at(first.end.column)
        } else {
            start
        };
    }
    let end = at(end + 1);
    if first.contains(end) {
        at(first.start.column)
    } else {
        end
    }
}
