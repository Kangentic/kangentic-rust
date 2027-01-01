//! Brackets around the cursor, and what a double click beside a bracket or a quote selects. Parts of
//! `bracketPairsImpl.js`, `bracketMatching.js` and `viewController.js`.

use super::Selection;
use crate::ranges::{Position, Range};
use crate::tokens::{Bracket, Brackets, TokenStyle, TokenType};
use crate::view::text::characters::has_right_to_left;

fn range_of(bracket: Bracket) -> Range {
    Range::new(
        Position::new(bracket.line, bracket.start + 1),
        Position::new(bracket.line, bracket.end + 1),
    )
}

/// The brackets that have both ends.
fn whole_pairs(brackets: &Brackets) -> impl Iterator<Item = (Range, Range)> {
    brackets
        .pairs()
        .filter_map(|(open, close)| Some((range_of(open), range_of(close?))))
}

/// The two brackets of which one is at a place: `matchBracket`.
#[must_use]
pub fn touching(brackets: &Brackets, place: Position) -> Option<(Range, Range)> {
    let touched = |(open, close): &(Range, Range)| {
        [*open, *close]
            .into_iter()
            .find(|bracket| bracket.contains(place))
            .map(|bracket| (bracket.start, bracket.end))
    };
    whole_pairs(brackets)
        .filter(|pair| touched(pair).is_some())
        .max_by_key(touched)
}

/// The nearest two brackets with a place between them: `findEnclosingBrackets`.
#[must_use]
pub fn around(brackets: &Brackets, place: Position) -> Option<(Range, Range)> {
    whole_pairs(brackets)
        .filter(|(open, close)| open.start < place && place < close.end)
        .last()
}

/// The first bracket that is not over at a place: `findNextBracket`.
fn next(brackets: &Brackets, place: Position) -> Option<Range> {
    brackets
        .pairs()
        .flat_map(|(open, close)| [Some(open), close])
        .flatten()
        .map(range_of)
        .filter(|bracket| place < bracket.end)
        .min_by_key(|bracket| bracket.start)
}

/// Where "Go to Bracket" goes from a place: `jumpToBracket`.
#[must_use]
pub fn bracket_to_go_to(brackets: &Brackets, place: Position) -> Position {
    if let Some((open, close)) = touching(brackets, place) {
        return if close.contains(place) {
            open.start
        } else {
            close.start
        };
    }
    around(brackets, place)
        .map(|(_, close)| close)
        .or_else(|| next(brackets, place))
        .map_or(place, |bracket| bracket.start)
}

/// What is between two brackets, for a place right after the first or right before the last.
#[must_use]
pub fn between_brackets(brackets: &Brackets, place: Position) -> Option<Selection> {
    let before = place.column.checked_sub(1).filter(|column| *column > 0);
    let opened = before
        .and_then(|column| touching(brackets, Position::new(place.line, column)))
        .filter(|(open, _)| open.end == place);
    let (open, close) =
        opened.or_else(|| touching(brackets, place).filter(|(_, close)| close.start == place))?;
    Some(Selection {
        anchor: open.end,
        cursor: close.start,
    })
}

/// What is between two quotes, for a place right after the first or right before the last. The tokens are given by
/// where they end.
#[must_use]
pub fn between_quotes(
    line: &[u16],
    tokens: &[(usize, TokenStyle)],
    place: Position,
) -> Option<Selection> {
    let offset = place.column - 1;
    let after = tokens.iter().position(|(end, _)| offset < *end);
    let at = after.or(tokens.len().checked_sub(1))?;
    let is_other = |(_, style): &(usize, TokenStyle)| style.token_type != TokenType::String;
    let first = tokens[..at]
        .iter()
        .rposition(is_other)
        .map_or(0, |index| index + 1);
    let last = tokens[at + 1..]
        .iter()
        .position(is_other)
        .map_or(tokens.len() - 1, |index| at + index);
    let start = first.checked_sub(1).map_or(0, |before| tokens[before].0);
    let end = tokens[last].0;
    if place.column != start + 2 && place.column != end {
        return None;
    }
    let quote = *line.get(start)?;
    let is_quote = ['"', '\'', '`'].map(|quote| quote as u16).contains(&quote);
    if !is_quote || line.get(end.checked_sub(1)?) != Some(&quote) {
        return None;
    }
    // A single quote is both, and monaco selects it backwards.
    let inside = line.get(start + 1..end - 1).unwrap_or_default();
    if has_right_to_left(inside) {
        return None;
    }
    Some(Selection {
        anchor: Position::new(place.line, start + 2),
        cursor: Position::new(place.line, end),
    })
}
