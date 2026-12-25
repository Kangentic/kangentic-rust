//! Finding a piece of text in all lines. A port of `textModelSearch.js` for what is within one line.

use std::ops::Range as Span;

use super::text::Text;
use super::words::is_separator;
use crate::ranges::{Position, Range};

/// `LIMIT_FIND_COUNT`
pub const MOST_MATCHES: usize = 999;

/// What is looked for.
#[derive(Clone, Debug)]
enum Needle {
    Exact(Vec<u16>),
    /// One that is also found in other cases.
    AnyCase(regex::Regex),
}

#[derive(Clone, Debug)]
pub struct Search {
    needle: Needle,
    whole_words: bool,
}

impl Search {
    /// Looks for a text of one line. There is nothing to look for in an empty one.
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
        Some(Self { needle, whole_words })
    }

    /// Every match in a text, up to `most`.
    #[must_use]
    pub fn all(&self, text: &Text, most: usize) -> Vec<Range> {
        let mut found = Vec::new();
        for (index, line) in text.lines().iter().enumerate() {
            let at = |offset: usize| Position::new(index + 1, offset + 1);
            let left = most - found.len();
            let spans = self.in_line(line);
            let valid = spans
                .into_iter()
                .filter(|span| !self.whole_words || is_whole(line, span));
            found.extend(
                valid
                    .take(left)
                    .map(|span| Range::new(at(span.start), at(span.end))),
            );
            if found.len() == most {
                break;
            }
        }
        found
    }

    fn in_line(&self, line: &[u16]) -> Vec<Span<usize>> {
        match &self.needle {
            Needle::Exact(needle) => {
                let mut spans = Vec::new();
                let mut from = 0;
                while let Some(place) = line
                    .get(from..)
                    .and_then(|rest| rest.windows(needle.len()).position(|piece| piece == needle))
                {
                    let start = from + place;
                    from = start + needle.len();
                    spans.push(start..from);
                }
                spans
            }
            Needle::AnyCase(pattern) => {
                let line = String::from_utf16_lossy(line);
                let (mut byte, mut unit) = (0, 0);
                let mut units_to = |to: usize| {
                    unit += line[byte..to].encode_utf16().count();
                    byte = to;
                    unit
                };
                pattern
                    .find_iter(&line)
                    .map(|found| units_to(found.start())..units_to(found.end()))
                    .collect()
            }
        }
    }
}

/// Whether no word goes on past either end: `isValidMatch`.
fn is_whole(line: &[u16], span: &Span<usize>) -> bool {
    let ends = |outside: Option<&u16>, inside: Option<&u16>| {
        outside.is_none_or(|unit| is_separator(*unit)) || inside.is_some_and(|unit| is_separator(*unit))
    };
    let inside = &line[span.clone()];
    let before = span.start.checked_sub(1).and_then(|index| line.get(index));
    ends(before, inside.first()) && ends(line.get(span.end), inside.last())
}
