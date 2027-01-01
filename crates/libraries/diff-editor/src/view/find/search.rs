//! Finding something in a text. A port of `textModelSearch.js`, and of what `textModel.js` and `pieceTreeBase.js` do
//! around it.

use std::ops::Range as Span;
use std::rc::Rc;

use crate::ranges::{Position, Range};
use crate::view::text::Text;
use crate::view::text::characters::is_high_surrogate;
use crate::view::text::words::is_separator;

/// `LIMIT_FIND_COUNT`
pub const MOST_MATCHES: usize = 999;
const LINE_FEED: u16 = 0x0A;

/// Finds the first match that starts at an offset or after it.
pub type Finder<'text> = Box<dyn FnMut(usize) -> Option<Span<usize>> + 'text>;

/// A regular expression. In the page it is one of the browser's own, so it means what it means there.
pub trait Pattern {
    fn finder<'text>(&'text self, text: &'text [u16]) -> Finder<'text>;
}

/// What is looked for.
#[derive(Clone)]
enum Needle {
    Exact(Vec<u16>),
    /// One that is also found in other cases.
    AnyCase(regex::Regex),
    Pattern(Rc<dyn Pattern>),
}

impl Needle {
    fn finder<'text>(&'text self, text: &'text [u16]) -> Finder<'text> {
        match self {
            Self::Exact(needle) => Box::new(move |from| {
                let mut places = text.get(from..)?.windows(needle.len());
                let start = from + places.position(|piece| piece == needle)?;
                Some(start..start + needle.len())
            }),
            Self::AnyCase(pattern) => {
                let text = String::from_utf16_lossy(text);
                let (mut byte, mut unit) = (0, 0);
                Box::new(move |from| {
                    // The searches of a text only go forward.
                    for character in text[byte..].chars() {
                        if unit >= from {
                            break;
                        }
                        unit += character.len_utf16();
                        byte += character.len_utf8();
                    }
                    let found = pattern.find_at(&text, byte)?;
                    let mut unit_at = |to: usize| {
                        unit += text[byte..to].encode_utf16().count();
                        byte = to;
                        unit
                    };
                    Some(unit_at(found.start())..unit_at(found.end()))
                })
            }
            Self::Pattern(pattern) => pattern.finder(text),
        }
    }
}

/// The matches of a piece of text, one after the other: `Searcher`.
struct Matches<'text> {
    text: &'text [u16],
    finder: Finder<'text>,
    whole_words: bool,
    from: usize,
    last: Option<Span<usize>>,
}

impl Iterator for Matches<'_> {
    type Item = Span<usize>;

    fn next(&mut self) -> Option<Span<usize>> {
        loop {
            if self
                .last
                .as_ref()
                .is_some_and(|last| last.end == self.text.len())
            {
                return None;
            }
            let found = (self.finder)(self.from)?;
            self.from = found.end;
            if self.last.as_ref() == Some(&found) {
                // Only an empty match is found again, until the search starts after the next character.
                let is_pair = self
                    .text
                    .get(self.from)
                    .copied()
                    .is_some_and(is_high_surrogate);
                self.from += if is_pair { 2 } else { 1 };
                continue;
            }
            self.last = Some(found.clone());
            if !self.whole_words || is_whole(self.text, &found) {
                return Some(found);
            }
        }
    }
}

/// Several lines as one text, with a line feed between each two.
struct Joined {
    units: Vec<u16>,
    /// Where each line starts.
    starts: Vec<usize>,
    first: Position,
}

impl Joined {
    fn new(text: &Text, Range { start, end }: Range) -> Self {
        let mut joined = Self {
            units: Vec::new(),
            starts: Vec::new(),
            first: start,
        };
        for line in start.line..=end.line {
            if line > start.line {
                joined.units.push(LINE_FEED);
            }
            joined.starts.push(joined.units.len());
            joined
                .units
                .extend_from_slice(piece(text, line, start, end).0);
        }
        joined
    }

    fn place(&self, offset: usize) -> Position {
        let index = self.starts.partition_point(|start| *start <= offset).max(1) - 1;
        let column = offset - self.starts[index] + if index == 0 { self.first.column } else { 1 };
        Position::new(self.first.line + index, column)
    }

    fn range(&self, span: &Span<usize>) -> Range {
        Range::new(self.place(span.start), self.place(span.end))
    }
}

/// What is between two places in one line, and where it starts there.
fn piece(text: &Text, line: usize, start: Position, end: Position) -> (&[u16], usize) {
    let units = text.line(line);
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
    (&units[from..to.max(from)], from)
}

fn in_line(line: usize, from: usize, span: &Span<usize>) -> Range {
    let at = |offset: usize| Position::new(line, from + offset + 1);
    Range::new(at(span.start), at(span.end))
}

#[derive(Clone)]
pub struct Search {
    needle: Needle,
    whole_words: bool,
    goes_over_lines: bool,
}

impl Search {
    /// Looks for a text. There is nothing to look for in an empty one.
    #[must_use]
    pub fn new(text: &str, matches_case: bool, whole_words: bool) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let has_case = text.to_lowercase() != text.to_uppercase();
        let needle = if matches_case || !has_case {
            Needle::Exact(text.encode_utf16().collect())
        } else {
            let pattern = format!("(?i){}", regex::escape(text));
            Needle::AnyCase(regex::Regex::new(&pattern).ok()?)
        };
        Some(Self {
            needle,
            whole_words,
            goes_over_lines: text.contains('\n'),
        })
    }

    /// Looks for what a pattern matches. `source` is what it was made of.
    #[must_use]
    pub fn by_pattern(source: &str, pattern: Rc<dyn Pattern>, whole_words: bool) -> Self {
        Self {
            needle: Needle::Pattern(pattern),
            whole_words,
            goes_over_lines: goes_over_lines(source),
        }
    }

    fn matches<'text>(&'text self, text: &'text [u16], from: usize) -> Matches<'text> {
        Matches {
            text,
            finder: self.needle.finder(text),
            whole_words: self.whole_words,
            from,
            last: None,
        }
    }

    /// Every match in a text, up to `most`.
    #[must_use]
    pub fn all(&self, text: &Text, most: usize) -> Vec<Range> {
        self.within(text, Range::new(Position::new(1, 1), text.end()), most)
    }

    /// Every match in a range, up to `most`. What is around the range does not count, for whole words either.
    /// Kept from 0.74.0: a text that starts in the range and goes on past its end is a match, unless whole words are
    /// looked for.
    #[must_use]
    pub fn within(&self, text: &Text, range: Range, most: usize) -> Vec<Range> {
        if self.goes_over_lines {
            let joined = Joined::new(text, range);
            let found = self.matches(&joined.units, 0).take(most);
            return found.map(|span| joined.range(&span)).collect();
        }
        let may_go_past = !self.whole_words && !matches!(self.needle, Needle::Pattern(_));
        let mut found = Vec::new();
        for line in range.start.line..=range.end.line {
            let (mut units, from) = piece(text, line, range.start, range.end);
            let end = units.len();
            if may_go_past && line == range.end.line {
                units = &text.line(line)[from..];
            }
            let matches = self.matches(units, 0).take(most - found.len());
            let matches = matches.take_while(|span| !may_go_past || span.start < end);
            found.extend(matches.map(|span| in_line(line, from, &span)));
            if found.len() == most {
                break;
            }
        }
        found
    }

    /// The next match from a place on. After the last one comes the first: `findNextMatch`.
    #[must_use]
    pub fn next(&self, text: &Text, from: Position) -> Option<Range> {
        let start = Position::new(1, 1);
        if self.goes_over_lines {
            let first = Position::new(from.line, 1);
            let joined = Joined::new(text, Range::new(first, text.end()));
            let found = self.matches(&joined.units, from.column - 1).next();
            return match found {
                Some(span) => Some(joined.range(&span)),
                None if from == start => None,
                None => self.next(text, start),
            };
        }
        if !matches!(self.needle, Needle::Pattern(_)) {
            let after = self.within(text, Range::new(from, text.end()), 1);
            let end = Position::new(from.line, text.last_column(from.line));
            return after.first().copied().or_else(|| {
                let before = self.within(text, Range::new(start, end), 1);
                before.first().copied()
            });
        }
        let first_in = |line: usize, column: usize| {
            let found = self.matches(text.line(line), column - 1).next()?;
            Some(in_line(line, 0, &found))
        };
        let count = text.count();
        first_in(from.line, from.column).or_else(|| {
            let mut lines = (0..count).map(|index| (from.line + index) % count + 1);
            lines.find_map(|line| first_in(line, 1))
        })
    }

    /// The last match before a place. Before the first one comes the last: `findPreviousMatch`.
    #[must_use]
    pub fn previous(&self, text: &Text, from: Position) -> Option<Range> {
        if self.goes_over_lines {
            let before = Range::new(Position::new(1, 1), from);
            let found = self.within(text, before, 10 * MOST_MATCHES).pop();
            return match found {
                None if from != text.end() => self.previous(text, text.end()),
                found => found,
            };
        }
        let last_in = |line: usize, units: &[u16]| {
            let found = self.matches(units, 0).last()?;
            Some(in_line(line, 0, &found))
        };
        let count = text.count();
        last_in(from.line, &text.line(from.line)[..from.column - 1]).or_else(|| {
            let mut lines = (1..=count).map(|index| (count + from.line - index - 1) % count + 1);
            lines.find_map(|line| last_in(line, text.line(line)))
        })
    }
}

/// Whether a regular expression can match more than one line, by how it is written: `isMultilineRegexSource`.
#[must_use]
pub fn goes_over_lines(source: &str) -> bool {
    let mut characters = source.chars();
    while let Some(character) = characters.next() {
        let is_over = match character {
            '\n' => true,
            '\\' => matches!(characters.next(), Some('n' | 'r' | 'W')),
            _ => false,
        };
        if is_over {
            return true;
        }
    }
    false
}

/// Whether no word goes on past either end: `isValidMatch`.
fn is_whole(line: &[u16], span: &Span<usize>) -> bool {
    let ends = |outside: Option<&u16>, inside: Option<&u16>| {
        let parts = |unit: &u16| is_separator(*unit) || matches!(*unit, 0x0A | 0x0D);
        outside.is_none_or(parts) || inside.is_some_and(|unit| is_separator(*unit))
    };
    let inside = &line[span.clone()];
    let before = span.start.checked_sub(1).and_then(|index| line.get(index));
    ends(before, inside.first()) && ends(line.get(span.end), inside.last())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use proptest::prelude::*;

    use super::*;

    /// One of the page, as far as these tests need it.
    struct Compiled(regex::Regex);

    impl Pattern for Compiled {
        fn finder<'text>(&'text self, text: &'text [u16]) -> Finder<'text> {
            let text = String::from_utf16_lossy(text);
            let units = |byte: usize| text[..byte].encode_utf16().count();
            let mut found = Vec::new();
            for from in (0..=text.len()).filter(|byte| text.is_char_boundary(*byte)) {
                let span = self.0.find_at(&text, from);
                found.push((
                    units(from),
                    span.map(|span| units(span.start())..units(span.end())),
                ));
            }
            Box::new(move |from| found.iter().find(|(own, _)| *own >= from)?.1.clone())
        }
    }

    /// What is looked for, and whether it is a pattern. A text is looked for in its case or in any.
    #[derive(Clone, Debug)]
    enum Sought {
        Text(String, bool),
        Pattern(&'static str),
    }

    impl Sought {
        fn needle(&self) -> Needle {
            match self {
                Self::Text(text, matches_case) => {
                    Search::new(text, *matches_case, false).unwrap().needle
                }
                Self::Pattern(source) => {
                    Needle::Pattern(Rc::new(Compiled(regex::Regex::new(source).unwrap())))
                }
            }
        }
    }

    fn any_sought() -> impl Strategy<Value = Sought> {
        // Most of them match nothing at all somewhere.
        let sources = vec![
            "", "a*", "^", "$", "\\b", "b|", "[^a]*", "a?B?", "(?s).", "\n*", "ab", "\\s+",
        ];
        prop_oneof![
            ("[aAbB ßſé😀\n]{1,3}", any::<bool>())
                .prop_map(|(text, matches_case)| Sought::Text(text, matches_case)),
            prop::sample::select(sources).prop_map(Sought::Pattern),
        ]
    }

    fn any_text() -> impl Strategy<Value = String> {
        prop_oneof![4 => "[aAbB .ßſé😀\n]{0,40}", 1 => any::<String>()]
    }

    proptest! {
        /// Nothing looks for a search that stands still, so it must never do.
        #[test]
        fn a_search_ends_after_two_looks_for_each_unit(
            sought in any_sought(),
            text in any_text(),
            whole_words in any::<bool>(),
            from in any::<prop::sample::Index>(),
        ) {
            let units: Vec<u16> = text.encode_utf16().collect();
            let looks = Cell::new(0);
            let needle = sought.needle();
            let mut finder = needle.finder(&units);
            let most = 2 * units.len() + 2;
            let matches = Matches {
                text: &units,
                finder: Box::new(|from| {
                    looks.set(looks.get() + 1);
                    assert!(looks.get() <= most, "more than {most} looks");
                    finder(from)
                }),
                whole_words,
                from: from.index(units.len() + 1),
                last: None,
            };
            let found: Vec<_> = matches.collect();
            for pair in found.windows(2) {
                prop_assert!(pair[0].end <= pair[1].start && pair[0] != pair[1], "{pair:?}");
            }
            prop_assert!(found.iter().all(|span| span.start <= span.end && span.end <= units.len()));
        }

        #[test]
        fn what_is_found_is_in_the_text_and_found_again(
            sought in any_sought(),
            text in any_text(),
            whole_words in any::<bool>(),
            goes_over_lines in any::<bool>(),
            line in any::<prop::sample::Index>(),
            column in any::<prop::sample::Index>(),
        ) {
            let search = Search { needle: sought.needle(), whole_words, goes_over_lines };
            let text = Text::new(&text);
            let line = line.index(text.count()) + 1;
            let from = Position::new(line, column.index(text.last_column(line)) + 1);
            let all = search.all(&text, usize::MAX);
            prop_assert!(all.len() <= text.length() + text.count());
            for Range { start, end } in &all {
                prop_assert!(start <= end && *end <= text.end());
            }
            // Within a line a search may see other ends of words and lines than from its start.
            for found in [search.next(&text, from), search.previous(&text, from)].into_iter().flatten() {
                prop_assert!(found.start <= found.end && found.end <= text.end());
            }
            if let Some(first) = all.first() {
                prop_assert_eq!(search.next(&text, Position::new(1, 1)), Some(*first));
            }
        }
    }
}
