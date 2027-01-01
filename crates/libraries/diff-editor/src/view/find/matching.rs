//! Which of a list fit what is typed, and which of them come first. Parts of `filters.js` and `comparers.js`.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Range;

/// What is bold in a label, in units.
pub type Piece = Range<usize>;

/// Past this much of a label no first letters are looked for.
const LONGEST: usize = 60;
/// How long a pattern of small or of large letters alone can be.
const LONGEST_PATTERN: usize = 30;
/// How many large letters any other pattern can have.
const MOST_LARGE: usize = 5;
/// The signs in the order the browser has them in, all of them before the digits and the letters.
const SIGNS: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

fn lower(unit: u16) -> u16 {
    let letter = char::from_u32(u32::from(unit));
    let mut lower = letter.into_iter().flat_map(char::to_lowercase);
    match (lower.next(), lower.next()) {
        (Some(letter), None) => u16::try_from(letter).unwrap_or(unit),
        _ => unit,
    }
}

fn is_upper(unit: u16) -> bool {
    (u16::from(b'A')..=u16::from(b'Z')).contains(&unit)
}

fn is_lower(unit: u16) -> bool {
    (u16::from(b'a')..=u16::from(b'z')).contains(&unit)
}

fn is_digit(unit: u16) -> bool {
    (u16::from(b'0')..=u16::from(b'9')).contains(&unit)
}

fn is_letter_or_digit(unit: u16) -> bool {
    is_lower(unit) || is_upper(unit) || is_digit(unit)
}

/// The parts of a label that fit what is typed: `matchesFuzzy`. A `*` stands for any text.
#[must_use]
pub fn matches(typed: &str, label: &str) -> Option<Vec<Piece>> {
    let can_be_first_letters = can_be_first_letters(typed);
    let typed: Vec<u16> = typed.encode_utf16().map(lower).collect();
    let own: Vec<u16> = label.encode_utf16().collect();
    find_in_order(&typed, &own)
        .map(|found| vec![found])
        .or_else(|| matches_first_letters(&typed, &own).filter(|_| can_be_first_letters))
}

/// From the first place of the first part to the last place of the last one, as the greedy pattern of the original does.
fn find_in_order(typed: &[u16], label: &[u16]) -> Option<Piece> {
    let label: Vec<u16> = label.iter().copied().map(lower).collect();
    let find = |part: &[u16], from: usize| {
        let last = label.len().checked_sub(part.len())?;
        (from..=last).find(|at| label[*at..].starts_with(part))
    };
    let mut parts = typed.split(|unit| *unit == u16::from(b'*'));
    let first = parts.next()?;
    let start = find(first, 0)?;
    let mut end = start + first.len();
    let mut last = None;
    for part in parts {
        end = find(part, end)? + part.len();
        last = Some(part);
    }
    if let Some(part) = last {
        // The same part again further on.
        while let Some(next) = find(part, end - part.len() + 1) {
            end = next + part.len();
            if part.is_empty() && end == label.len() {
                break;
            }
        }
    }
    Some(start..end)
}

fn part_of(units: &[u16], is_one: impl Fn(u16) -> bool) -> f64 {
    let count = |count: usize| crate::view::text::wrap::as_float(count);
    count(units.iter().filter(|unit| is_one(**unit)).count()) / count(units.len())
}

/// `isCamelCasePattern`, for what is typed as it is.
fn can_be_first_letters(typed: &str) -> bool {
    let count = |is_one: fn(u16) -> bool| typed.encode_utf16().filter(|unit| is_one(*unit)).count();
    let (large, small) = (count(is_upper), count(is_lower));
    if (large == 0 || small == 0) && !typed.contains([' ', '\t', '\n', '\r']) {
        typed.encode_utf16().count() <= LONGEST_PATTERN
    } else {
        large <= MOST_LARGE
    }
}

/// The first letters of the words of a label, with some that follow each: `matchesCamelCase`.
fn matches_first_letters(typed: &[u16], label: &[u16]) -> Option<Vec<Piece>> {
    let is_space = |unit: &u16| crate::view::text::characters::is_space(*unit);
    let start = label.iter().position(|unit| !is_space(unit))?;
    let end = label.iter().rposition(|unit| !is_space(unit))? + 1;
    let label = &label[start..end.min(start + LONGEST)];
    let (upper, small) = (part_of(label, is_upper), part_of(label, is_lower));
    let has_words = small > 0.2
        && upper < 0.8
        && part_of(label, is_letter_or_digit) > 0.6
        && part_of(label, is_digit) < 0.2;
    // The original also takes a label that is all in large letters. No label here is.
    if !has_words {
        return None;
    }
    let mut search = FirstLetters {
        typed,
        label,
        failed: HashSet::new(),
    };
    let mut from = 0;
    while from < label.len() {
        if let Some(found) = search.from(0, from) {
            return Some(found);
        }
        from = next_word(label, from + 1);
    }
    None
}

/// `nextAnchor`
fn next_word(label: &[u16], from: usize) -> usize {
    let starts = |at: usize| {
        let unit = label[at];
        is_upper(unit) || is_digit(unit) || (at > 0 && !is_letter_or_digit(label[at - 1]))
    };
    (from..label.len())
        .find(|at| starts(*at))
        .unwrap_or(label.len())
}

struct FirstLetters<'label> {
    typed: &'label [u16],
    label: &'label [u16],
    /// Where it was tried without luck, so that a long text does not take forever.
    failed: HashSet<(usize, usize)>,
}

impl FirstLetters<'_> {
    fn from(&mut self, typed: usize, at: usize) -> Option<Vec<Piece>> {
        let Some(wanted) = self.typed.get(typed) else {
            return Some(Vec::new());
        };
        if self.label.get(at).is_none_or(|own| lower(*own) != *wanted)
            || self.failed.contains(&(typed, at))
        {
            return None;
        }
        let mut next = at + 1;
        let mut rest = self.from(typed + 1, next);
        while rest.is_none() {
            next = next_word(self.label, next);
            if next >= self.label.len() {
                break;
            }
            rest = self.from(typed + 1, next);
            next += 1;
        }
        let Some(mut rest) = rest else {
            self.failed.insert((typed, at));
            return None;
        };
        match rest.first_mut().filter(|first| first.start == at + 1) {
            Some(first) => first.start = at,
            None => rest.insert(0, at..at + 1),
        }
        Some(rest)
    }
}

/// Where the characters of a label stand in the order of the browser.
fn places_of(label: &str) -> Vec<(usize, char)> {
    let signs = label.replace('\u{2026}', "...");
    let place = |letter: char| SIGNS.find(letter).unwrap_or(SIGNS.len());
    signs
        .chars()
        .map(|letter| (place(letter), letter))
        .collect()
}

/// Which of two labels comes first: `compareAnything`. `typed` is in small letters.
///
/// The original asks the browser which name is first in the language of the reader. For the English labels here that is
/// the order of the letters, with all signs before them.
#[must_use]
pub fn compare(one: &str, other: &str, typed: &str) -> Ordering {
    let (one, other) = (one.to_lowercase(), other.to_lowercase());
    let (starts, other_starts) = (one.starts_with(typed), other.starts_with(typed));
    let length = |label: &str| label.encode_utf16().count();
    let by_length = if starts && other_starts {
        length(&one).cmp(&length(&other))
    } else {
        Ordering::Equal
    };
    other_starts
        .cmp(&starts)
        .then(by_length)
        .then_with(|| other.ends_with(typed).cmp(&one.ends_with(typed)))
        .then_with(|| places_of(&one).cmp(&places_of(&other)))
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_label_fits_what_is_typed_as_in_monaco() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "fitting-labels") {
            let (typed, label): (String, String) = (case.argument(0), case.argument(1));
            let pieces = matches(&typed, &label).map(|pieces| {
                let pieces = pieces.into_iter();
                let pieces = pieces.map(|piece| json!({ "start": piece.start, "end": piece.end }));
                pieces.collect::<Vec<_>>()
            });
            case.assert_returns(&pieces);
        }
    }
}
