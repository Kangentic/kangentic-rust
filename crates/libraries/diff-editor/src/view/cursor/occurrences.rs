//! Where else the word at the cursor, or the selected text, stands. A port of `wordHelper.js`,
//! `tokenizationTextModelPart.js`, `textualHighlightProvider.js` and the highlighter in `multicursor.js`.

use std::ops::Range as Span;
use std::sync::LazyLock;

use super::Selection;
use crate::ranges::{Position, Range};
use crate::tokens::{JsRegex, LanguageId};
use crate::view::draw::coloring::Coloring;
use crate::view::find::search::{MOST_MATCHES, Search};
use crate::view::text::Text;
use crate::view::text::characters::is_blank;

/// How much of a long line is looked at for a word, and how far each look goes back.
const LONGEST: i64 = 1000;
const STEP: i64 = 15;
/// `selectionHighlightMaxLength`
const LONGEST_SELECTION: usize = 200;

/// `DEFAULT_WORD_REGEXP`
static USUAL_WORD: LazyLock<Option<JsRegex>> = LazyLock::new(|| {
    let source =
        r#"(-?\d*\.\d\w*)|([^\`\~\!\@\#\$\%\^\&\*\(\)\-\=\+\[\{\]\}\\\|\;\:\'\"\,\.\<\>\/\?\s]+)"#;
    JsRegex::new(source, false)
});

/// A piece of a line, with where each of its characters is in bytes.
struct Piece {
    text: String,
    /// The byte each unit starts at, and the length at the end. The second half of a character is within it.
    bytes: Vec<usize>,
}

impl Piece {
    fn new(units: &[u16]) -> Self {
        let text = String::from_utf16_lossy(units);
        let mut bytes = Vec::with_capacity(units.len() + 1);
        for (byte, character) in text.char_indices() {
            bytes.push(byte);
            if character.len_utf16() == 2 {
                bytes.push(byte + 1);
            }
        }
        bytes.push(text.len());
        Self { text, bytes }
    }

    fn unit_at(&self, byte: usize) -> usize {
        self.bytes.partition_point(|start| *start < byte)
    }

    /// The first match from a unit on.
    fn find(&self, pattern: &JsRegex, from: usize) -> Option<Span<usize>> {
        let from = *self.bytes.get(from)?;
        let from = (from..=self.text.len()).find(|byte| self.text.is_char_boundary(*byte))?;
        let found = pattern.find_at(&self.text, from)?;
        Some(self.unit_at(found.start)..self.unit_at(found.end))
    }

    /// `_findRegexMatchEnclosingPosition`
    fn find_around(
        &self,
        pattern: &JsRegex,
        from: usize,
        place: i64,
        stop: i64,
    ) -> Option<Span<usize>> {
        let mut from = from;
        loop {
            let found = self.find(pattern, from)?;
            let start = signed(found.start);
            if start <= place && signed(found.end) >= place {
                return Some(found);
            }
            if (stop > 0 && start > stop) || found.is_empty() {
                return None;
            }
            from = found.end;
        }
    }
}

fn signed(offset: usize) -> i64 {
    i64::try_from(offset).unwrap_or(i64::MAX)
}

fn unsigned(offset: i64) -> usize {
    usize::try_from(offset).unwrap_or(0)
}

/// A word of a line, as the offsets of its ends: `getWordAtText`. `first` is where the stretch starts in the line.
fn word_in(stretch: &[u16], first: usize, column: usize, pattern: &JsRegex) -> Option<Span<usize>> {
    let mut stretch = stretch;
    let mut first = signed(first);
    if signed(stretch.len()) > LONGEST {
        // The original takes the column in the line for one in the stretch.
        let start = signed(column) - LONGEST / 2;
        if start > 0 {
            first += start;
        }
        let end = (column + unsigned(LONGEST / 2)).min(stretch.len());
        stretch = &stretch[unsigned(start).min(end)..end];
    }
    let place = signed(column) - 1 - first;
    let piece = Piece::new(stretch);
    let mut stop = -1;
    let mut found = None;
    for step in 1.. {
        let from = place - STEP * step;
        let next = piece.find_around(pattern, unsigned(from), place, stop);
        if next.is_none() && found.is_some() {
            break;
        }
        found = next;
        if from <= 0 {
            break;
        }
        stop = from;
    }
    let found = found?;
    let at = |offset: usize| unsigned(first + signed(offset));
    Some(at(found.start)..at(found.end))
}

/// The word at a place, by what the language there calls a word: `getWordAtPosition`. For a place outside of the text
/// it looks at the nearest one, and the word still has to reach the column that was asked for.
#[must_use]
pub fn word_at(text: &Text, coloring: &Coloring, place: Position) -> Option<Range> {
    let asked = place.column - 1;
    let place = text.valid(place);
    let line = text.line(place.line);
    let offset = place.column - 1;
    let find = |(stretch, language): (Span<usize>, LanguageId)| {
        let pattern = language.settings().word.as_ref().or(USUAL_WORD.as_ref())?;
        let word = word_in(&line[stretch.clone()], stretch.start, place.column, pattern)?;
        (word.start <= asked && asked <= word.end).then_some(word)
    };
    let (own, before) = coloring.stretches_at(text, place.line, offset);
    let word = find(own).or_else(|| before.and_then(find))?;
    let at = |offset: usize| Position::new(place.line, offset + 1);
    Some(Range::new(at(word.start), at(word.end)))
}

fn content(text: &Text, range: Range) -> String {
    let line = text.line(range.start.line);
    String::from_utf16_lossy(&line[range.start.column - 1..range.end.column - 1])
}

/// The word to mark for a selection, when it is within one: `_run`. The selection can be of a text that is gone.
#[must_use]
pub fn word_to_mark(text: &Text, coloring: &Coloring, selection: Selection) -> Option<Range> {
    let Range { start, end } = selection.range();
    if start.line != end.line {
        return None;
    }
    let word = word_at(text, coloring, start)?;
    (word.start.column <= start.column && end.column <= word.end.column).then_some(word)
}

/// Every place a word stands.
#[must_use]
pub fn same_words(text: &Text, word: Range) -> Vec<Range> {
    if text.is_huge() {
        return Vec::new();
    }
    let search = Search::new(&content(text, word), true, true);
    search.map_or_else(Vec::new, |search| search.all(text, MOST_MATCHES))
}

/// How the find widget compares texts, which marking the selected text goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Matching {
    pub case: bool,
    pub whole_words: bool,
}

/// Every other place the selected text stands. Nothing for more than a line, for blanks and for a long text.
#[must_use]
pub fn same_texts(text: &Text, selection: Selection, matching: Matching) -> Vec<Range> {
    let own = selection.range();
    if own.start.line != own.end.line || own.is_empty() {
        return Vec::new();
    }
    places_beside(text, &[selection], &content(text, own), matching)
}

/// Whether several selections have the same text. All but the first have to have one: `modelRangesContainSameText`.
pub(in crate::view) fn are_same_texts(
    text: &Text,
    selections: &[Selection],
    in_case: bool,
) -> bool {
    let read = |selection: &Selection| {
        let read = text.between(selection.range(), "\n");
        if in_case { read } else { read.to_lowercase() }
    };
    selections.split_first().is_none_or(|(first, others)| {
        let first = read(first);
        let mut others = others.iter();
        others.all(|other| !other.range().is_empty() && read(other) == first)
    })
}

/// Every place a text stands but the selections: `_setState`.
pub(in crate::view) fn places_beside(
    text: &Text,
    selections: &[Selection],
    searched: &str,
    matching: Matching,
) -> Vec<Range> {
    let is_blank_only = searched.encode_utf16().all(is_blank);
    let is_long = searched.encode_utf16().count() > LONGEST_SELECTION;
    if text.is_huge() || is_blank_only || is_long {
        return Vec::new();
    }
    let search = Search::new(searched, matching.case, matching.whole_words);
    let mut found = search.map_or_else(Vec::new, |search| search.all(text, MOST_MATCHES));
    let mut selected: Vec<Range> = selections
        .iter()
        .map(|selection| selection.range())
        .collect();
    selected.sort_by_key(|range| (range.start, range.end));
    let mut selected = selected.into_iter().peekable();
    found.retain(|range| {
        let place = (range.start, range.end);
        while let Some(own) = selected.peek().copied() {
            match place.cmp(&(own.start, own.end)) {
                std::cmp::Ordering::Less => return own.is_empty() || range.end <= own.start,
                std::cmp::Ordering::Equal => {
                    selected.next();
                    return false;
                }
                std::cmp::Ordering::Greater => {
                    selected.next();
                }
            }
        }
        true
    });
    found
}
