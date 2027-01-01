//! A text as an editor holds it: its lines, and how wide a tab is in it. Parts of `textModel.js` and all of
//! `indentationGuesser.js`.

pub(super) mod characters;
pub mod font;
pub(super) mod graphemes;
pub mod words;
pub mod wrap;

use super::text::characters::{SPACE, TAB, first_not_blank, is_high_surrogate};
use crate::ranges::{Position, Range};

/// Past either of these monaco colors nothing, wraps nothing and folds nothing.
const LONGEST: usize = 20 * 1024 * 1024;
const MOST_LINES: usize = 300_000;
/// Past this it looks for no links: `_MODEL_SYNC_LIMIT`.
const LONGEST_WITH_LINKS: usize = 50 * 1024 * 1024;

/// The tab width where a text says nothing about it.
const TAB_SIZE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    lines: Vec<Vec<u16>>,
    tab_size: usize,
    is_huge: bool,
    is_past_links: bool,
    /// Whether most of its lines end in `\r\n` or `\r`.
    has_returns: bool,
}

/// The lines of a text without their ends, which are `\r\n`, `\r` or `\n`.
#[must_use]
pub fn split_lines(text: &str) -> Vec<Vec<u16>> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let pieces = text.split_inclusive('\n').flat_map(|line| {
        let line = line
            .strip_suffix("\r\n")
            .or(line.strip_suffix('\n'))
            .unwrap_or(line);
        line.split('\r')
    });
    let mut lines: Vec<Vec<u16>> = pieces.map(|line| line.encode_utf16().collect()).collect();
    if text.is_empty() || text.ends_with('\n') {
        lines.push(Vec::new());
    }
    lines
}

impl Text {
    #[must_use]
    pub fn new(text: &str) -> Self {
        let lines = split_lines(text);
        let tab_size = guess_tab_size(&lines);
        Self::with_tab_size(lines, text, tab_size)
    }

    /// The text that takes this one's place. The width of a tab is not guessed again.
    #[must_use]
    pub fn replaced_by(&self, text: &str) -> Self {
        Self::with_tab_size(split_lines(text), text, self.tab_size)
    }

    /// The same text, with the width of a tab guessed from it.
    #[must_use]
    pub fn guessed_again(&self) -> Self {
        Self {
            tab_size: guess_tab_size(&self.lines),
            ..self.clone()
        }
    }

    fn with_tab_size(lines: Vec<Vec<u16>>, text: &str, tab_size: usize) -> Self {
        let returns = text.bytes().filter(|byte| *byte == b'\r').count();
        let read = Self {
            has_returns: returns * 2 > lines.len() - 1,
            lines,
            tab_size,
            is_huge: false,
            is_past_links: false,
        };
        let length = read.length();
        Self {
            is_huge: read.count() > MOST_LINES || length > LONGEST,
            is_past_links: length > LONGEST_WITH_LINKS,
            ..read
        }
    }

    #[must_use]
    pub fn lines(&self) -> &[Vec<u16>] {
        &self.lines
    }

    /// The line with a number, counted from 1. Empty for one that is not there.
    #[must_use]
    pub fn line(&self, number: usize) -> &[u16] {
        number
            .checked_sub(1)
            .and_then(|index| self.lines.get(index))
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.lines.len()
    }

    #[must_use]
    pub fn tab_size(&self) -> usize {
        self.tab_size
    }

    /// How its lines end, all in one way: `getEOL`.
    #[must_use]
    pub fn line_end(&self) -> &'static str {
        if self.has_returns { "\r\n" } else { "\n" }
    }

    /// How many units it has with the ends of its lines: `getValueLength`.
    #[must_use]
    pub fn length(&self) -> usize {
        let units: usize = self.lines.iter().map(Vec::len).sum();
        units + (self.lines.len() - 1) * self.line_end().len()
    }

    /// The place after so many units: `getPositionAt`. One in the middle of a line's end counts as a column past it.
    /// There is no place past the end, so nobody asks for one.
    #[must_use]
    pub fn place_at(&self, offset: usize) -> Position {
        let (mut line, mut rest) = (1, offset);
        let whole = |line| self.line(line).len() + self.line_end().len();
        while line < self.count() && rest >= whole(line) {
            rest -= whole(line);
            line += 1;
        }
        Position::new(line, rest + 1)
    }

    #[must_use]
    pub fn is_huge(&self) -> bool {
        self.is_huge
    }

    /// Whether it is too long to look for links in it: `isTooLargeForSyncing`.
    #[must_use]
    pub fn is_past_links(&self) -> bool {
        self.is_past_links
    }

    /// The column after the last character of a line.
    #[must_use]
    pub fn last_column(&self, line: usize) -> usize {
        self.line(line).len() + 1
    }

    #[must_use]
    pub fn end(&self) -> Position {
        Position::new(self.count(), self.last_column(self.count()))
    }

    /// The nearest place that is in the text and not inside a pair of units: `validatePosition`.
    #[must_use]
    pub fn valid(&self, position: Position) -> Position {
        let Position { line, column } = self.in_bounds(position);
        Position::new(line, column - usize::from(self.is_in_pair(line, column)))
    }

    fn in_bounds(&self, Position { line, column }: Position) -> Position {
        if line < 1 {
            return Position::new(1, 1);
        }
        if line > self.count() {
            return self.end();
        }
        Position::new(line, column.clamp(1, self.last_column(line)))
    }

    fn is_in_pair(&self, line: usize, column: usize) -> bool {
        let units = self.line(line);
        column > 1
            && column <= units.len()
            && units
                .get(column - 2)
                .is_some_and(|unit| is_high_surrogate(*unit))
    }

    /// The nearest range that is in the text. A pair of units that it cuts is in it: `validateRange`.
    #[must_use]
    pub fn valid_range(&self, range: Range) -> Range {
        let (mut start, mut end) = (self.in_bounds(range.start), self.in_bounds(range.end));
        if start == end {
            let place = self.valid(start);
            return Range::new(place, place);
        }
        start.column -= usize::from(self.is_in_pair(start.line, start.column));
        end.column += usize::from(self.is_in_pair(end.line, end.column));
        Range::new(start, end)
    }

    /// The text of a range, with `line_end` between its lines.
    #[must_use]
    pub fn between(&self, range: Range, line_end: &str) -> String {
        let Range { start, end } = self.valid_range(range);
        let mut text = String::new();
        for line in start.line..=end.line {
            let units = self.line(line);
            let from = if line == start.line {
                start.column - 1
            } else {
                0
            };
            let to = if line == end.line {
                end.column - 1
            } else {
                units.len()
            };
            if line > start.line {
                text.push_str(line_end);
            }
            text.push_str(&String::from_utf16_lossy(&units[from..to]));
        }
        text
    }
}

/// How the blanks before a line differ from those before the last one.
#[derive(Default)]
struct Difference {
    spaces: usize,
    looks_like_alignment: bool,
}

/// `spacesDiff`. `None` is for a difference that says nothing, which the original counts as none.
fn difference(
    before: &[u16],
    before_indent: usize,
    line: &[u16],
    indent: usize,
) -> Option<Difference> {
    let same = before[..before_indent]
        .iter()
        .zip(&line[..indent])
        .take_while(|(left, right)| left == right)
        .count();
    let count = |blanks: &[u16]| {
        let spaces = blanks.iter().filter(|unit| **unit == SPACE).count();
        (spaces, blanks.len() - spaces)
    };
    let (before_spaces, before_tabs) = count(&before[same..before_indent]);
    let (spaces, tabs) = count(&line[same..indent]);
    if (before_spaces > 0 && before_tabs > 0) || (spaces > 0 && tabs > 0) {
        return None;
    }
    let tabs_apart = before_tabs.abs_diff(tabs);
    let spaces_apart = before_spaces.abs_diff(spaces);
    if tabs_apart > 0 {
        return (spaces_apart % tabs_apart == 0).then(|| Difference {
            spaces: spaces_apart / tabs_apart,
            looks_like_alignment: false,
        });
    }
    // const a = b + c,
    //       d = b - c;
    let looks_like_alignment = spaces_apart > 0
        && spaces > 0
        && before.get(spaces - 1) == Some(&SPACE)
        && line.get(spaces).is_some_and(|unit| *unit != SPACE)
        && before.last() == Some(&u16::from(b','));
    Some(Difference {
        spaces: spaces_apart,
        looks_like_alignment,
    })
}

/// `guessIndentation`, for the standard settings of 4 spaces.
fn guess_tab_size(lines: &[Vec<u16>]) -> usize {
    const LINES_READ: usize = 10_000;
    // Even widths go first.
    const GUESSES: [usize; 7] = [2, 4, 6, 8, 3, 5, 7];
    let (mut with_tabs, mut with_spaces) = (0_usize, 0_usize);
    let mut found = [0_usize; 9];
    let (mut before, mut before_indent): (&[u16], usize) = (&[], 0);
    for line in lines.iter().take(LINES_READ) {
        let Some(indent) = first_not_blank(line) else {
            continue;
        };
        if line[..indent].contains(&TAB) {
            with_tabs += 1;
        } else if indent > 1 {
            with_spaces += 1;
        }
        let Difference {
            spaces,
            looks_like_alignment,
        } = difference(before, before_indent, line, indent).unwrap_or_default();
        if looks_like_alignment && spaces != TAB_SIZE {
            continue;
        }
        if let Some(count) = found.get_mut(spaces) {
            *count += 1;
        }
        (before, before_indent) = (line, indent);
    }
    if with_tabs > with_spaces {
        return TAB_SIZE;
    }
    let mut best = (0, TAB_SIZE);
    for guess in GUESSES {
        if found[guess] > best.0 {
            best = (found[guess], guess);
        }
    }
    // Two wins over four with two thirds of its lines.
    if best.1 == 4 && found[4] > 0 && found[2] > 0 && found[2] * 3 >= found[4] * 2 {
        return 2;
    }
    best.1
}
