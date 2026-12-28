//! Which brackets of a text belong together, and how deep each one is. A port of monaco's `bracketPairsTree`.
//!
//! Monaco keeps a tree, to change it while someone types. A text here is read once, so a stack is enough.

use std::collections::BTreeMap;

use super::theme::{StyledToken, TokenType};

/// Past this many open brackets, another one is text.
const DEEPEST: usize = 150;

/// The brackets of a language.
#[derive(Debug, Default)]
pub(crate) struct BracketKinds {
    /// The last in the alphabet first, so a longer one is found before one it starts with.
    kinds: Vec<BracketKind>,
}

#[derive(Debug)]
struct BracketKind {
    text: Vec<u16>,
    /// Which brackets it closes, or `None` for one that opens.
    closes: Option<Closes>,
}

#[derive(Debug, Default)]
struct Closes {
    any: Vec<Vec<u16>>,
    colored: Vec<Vec<u16>>,
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl BracketKinds {
    /// `brackets` and `colorizedBracketPairs` of a language.
    pub(super) fn new(pairs: &[(String, String)], colored: Option<&[(String, String)]>) -> Self {
        let is_whole = |pair: &&(String, String)| !pair.0.is_empty() && !pair.1.is_empty();
        let mut kinds: BTreeMap<Vec<u16>, Option<Closes>> = BTreeMap::new();
        let all: Vec<_> = pairs.iter().filter(is_whole).collect();
        let colored: Vec<_> = colored.map_or_else(
            // Many languages name < and > as brackets, and compare with them too.
            || {
                all.iter()
                    .copied()
                    .filter(|pair| (&*pair.0, &*pair.1) != ("<", ">"))
                    .collect()
            },
            |colored| colored.iter().filter(is_whole).collect(),
        );
        for (open, _) in all.iter().chain(&colored) {
            kinds.insert(units(open), None);
        }
        // A text that opens and closes counts as one that closes.
        for (is_colored, list) in [(false, &all), (true, &colored)] {
            for (open, close) in list {
                let closes = kinds
                    .entry(units(close))
                    .or_default()
                    .get_or_insert_default();
                closes.any.push(units(open));
                if is_colored {
                    closes.colored.push(units(open));
                }
            }
        }
        let kinds = kinds.into_iter().rev();
        Self {
            kinds: kinds
                .map(|(text, closes)| BracketKind { text, closes })
                .collect(),
        }
    }

    /// The first bracket in a piece of a line: where it is and which.
    fn first_in(&self, piece: &[u16]) -> Option<(usize, usize)> {
        if self.kinds.is_empty() {
            return None;
        }
        (0..piece.len()).find_map(|at| {
            let kind = self.kinds.iter().position(|kind| kind.is_at(piece, at))?;
            Some((at, kind))
        })
    }

    /// The bracket monaco takes a match for. It looks for the text in small letters, so a bracket a language names
    /// with a capital is never one.
    fn known(&self, kind: usize) -> Option<&BracketKind> {
        let kind = self.kinds.get(kind)?;
        let is_small = !kind.text.iter().any(|unit| is_capital(*unit));
        is_small.then_some(kind)
    }
}

fn is_capital(unit: u16) -> bool {
    (u16::from(b'A')..=u16::from(b'Z')).contains(&unit)
}

fn small(unit: u16) -> u16 {
    if is_capital(unit) { unit + 32 } else { unit }
}

fn is_word(unit: u16) -> bool {
    char::from_u32(u32::from(unit))
        .is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
}

impl BracketKind {
    fn is_at(&self, piece: &[u16], at: usize) -> bool {
        let end = at + self.text.len();
        let is_equal = piece.get(at..end).is_some_and(|found| {
            found
                .iter()
                .zip(&self.text)
                .all(|(unit, other)| small(*unit) == small(*other))
        });
        is_equal
            && self.is_apart(piece, at, self.text.first())
            && self.is_apart(piece, end, self.text.last())
    }

    /// Whether a word ends or starts there, which only a bracket made of letters asks for.
    fn is_apart(&self, piece: &[u16], at: usize, edge: Option<&u16>) -> bool {
        let asks = edge.is_some_and(|unit| is_word(*unit) || *unit == u16::from(b' '));
        let is_word_at = |index: Option<usize>| {
            index
                .and_then(|index| piece.get(index))
                .is_some_and(|unit| is_word(*unit))
        };
        !asks || is_word_at(at.checked_sub(1)) != is_word_at(Some(at))
    }
}

/// A bracket in a line, in UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    /// The line it is in, counted from 1.
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug)]
struct Pair {
    open: Bracket,
    close: Option<Bracket>,
    /// The pair around it.
    around: Option<usize>,
    /// How many pairs that count are around it.
    level: usize,
    /// Whether it has a color, and counts for the ones inside it.
    is_colored: bool,
}

/// The brackets of a text.
#[derive(Clone, Debug, Default)]
pub struct Brackets {
    /// In the order of their first bracket.
    pairs: Vec<Pair>,
    /// The ones that have a color with how deep they are, or with nothing when the other one is missing.
    colored: Vec<(Bracket, Option<usize>)>,
}

struct Open<'kind> {
    pair: usize,
    language: super::LanguageId,
    text: &'kind [u16],
}

impl Closes {
    fn has(list: &[Vec<u16>], open: &[u16]) -> bool {
        list.iter().any(|text| text == open)
    }
}

impl Brackets {
    /// Reads the brackets of lines with their tokens.
    pub fn read<'line>(
        lines: impl IntoIterator<Item = (&'line [u16], &'line [StyledToken])>,
    ) -> Self {
        let mut pairs: Vec<Pair> = Vec::new();
        let mut strays: Vec<Bracket> = Vec::new();
        let mut open: Vec<Open> = Vec::new();
        for (index, (units, tokens)) in lines.into_iter().enumerate() {
            for (language, start, end) in pieces(units, tokens) {
                let kinds = &language.settings().brackets;
                let mut at = start;
                while let Some((offset, which)) = kinds.first_in(&units[at..end]) {
                    let Some(kind) = kinds.known(which) else {
                        break;
                    };
                    let bracket = Bracket {
                        line: index + 1,
                        start: at + offset,
                        end: at + offset + kind.text.len(),
                    };
                    at = bracket.end;
                    let Some(closes) = &kind.closes else {
                        if open.len() < DEEPEST {
                            open.push(Open {
                                pair: pairs.len(),
                                language,
                                text: &kind.text,
                            });
                            pairs.push(Pair {
                                open: bracket,
                                close: None,
                                around: open.iter().nth_back(1).map(|open| open.pair),
                                level: 0,
                                is_colored: true,
                            });
                        }
                        continue;
                    };
                    let closed = open.iter().rposition(|open| {
                        open.language == language && Closes::has(&closes.any, open.text)
                    });
                    let Some(closed) = closed else {
                        strays.push(bracket);
                        continue;
                    };
                    let pair = &mut pairs[open[closed].pair];
                    pair.close = Some(bracket);
                    pair.is_colored = Closes::has(&closes.colored, open[closed].text);
                    open.truncate(closed);
                }
            }
        }
        let mut colored: Vec<_> = strays.into_iter().map(|bracket| (bracket, None)).collect();
        for index in 0..pairs.len() {
            let around = pairs[index].around.map(|around| pairs[around]);
            let level = around.map_or(0, |around| around.level + usize::from(around.is_colored));
            pairs[index].level = level;
            let Pair {
                open,
                close,
                is_colored,
                ..
            } = pairs[index];
            if is_colored {
                colored.push((open, close.map(|_| level)));
                colored.extend(close.map(|close| (close, Some(level))));
            }
        }
        colored.sort_by_key(|(bracket, _)| (bracket.line, bracket.start));
        Self { pairs, colored }
    }

    /// The brackets of a line that have a color, with how deep each is. One with no partner has no depth.
    #[must_use]
    pub fn colored(&self, line: usize) -> &[(Bracket, Option<usize>)] {
        let start = self
            .colored
            .partition_point(|(bracket, _)| bracket.line < line);
        let end = self
            .colored
            .partition_point(|(bracket, _)| bracket.line <= line);
        &self.colored[start..end]
    }

    /// Each first bracket with its last one, in the order of the text.
    pub fn pairs(&self) -> impl Iterator<Item = (Bracket, Option<Bracket>)> {
        self.pairs.iter().map(|pair| (pair.open, pair.close))
    }
}

/// The pieces of a line whose brackets count. Tokens that look the same are one, as in monaco, so a bracket can be in
/// two of them.
fn pieces(
    units: &[u16],
    tokens: &[StyledToken],
) -> impl Iterator<Item = (super::LanguageId, usize, usize)> {
    let mut index = 0;
    let offset = |index: usize| {
        let next: Option<&StyledToken> = tokens.get(index);
        next.map_or(units.len(), |token| {
            (token.offset as usize).min(units.len())
        })
    };
    std::iter::from_fn(move || {
        loop {
            let first = tokens.get(index)?;
            let start = offset(index);
            index += 1;
            while tokens.get(index).is_some_and(|token| {
                (token.style, token.language, token.brackets_count)
                    == (first.style, first.language, first.brackets_count)
            }) {
                index += 1;
            }
            if first.brackets_count && first.style.token_type == TokenType::Other {
                return Some((first.language, start, offset(index)));
            }
        }
    })
}
