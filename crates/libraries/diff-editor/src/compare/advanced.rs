//! `defaultLinesDiffComputer.js`, `lineSequence.js`, `linesSliceCharSequence.js` and the part of `rangeMapping.js` it
//! ends with. The original can also find lines that moved, which the app leaves off, so `computeMovedLines.js` is not
//! here.

use super::algorithms::{Sequence, SequenceDiff, Span, dynamic_programming, myers};
use super::heuristics::{
    extend_to_words, optimize, remove_short_lines_between, remove_short_matches,
    remove_short_text_between,
};
use super::{CompareOptions, Deadline, Pace, js_trim, js_trim_end, js_trim_start};
use crate::ranges::{Change, InnerChange, LineRange, LinesDiff, Position, Range};
use std::cmp::min;
use std::collections::HashMap;

const LINE_FEED: u16 = 10;
const CARRIAGE_RETURN: u16 = 13;
const TAB: u16 = 9;
const SPACE: u16 = 32;

pub(super) async fn compare<P: Pace>(
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    options: CompareOptions,
    pace: &P,
) -> LinesDiff {
    if original.len() <= 1 && original == modified {
        return LinesDiff::default();
    }
    if is_empty_text(original) || is_empty_text(modified) {
        return LinesDiff {
            changes: vec![Change {
                original: LineRange::new(1, original.len() + 1),
                modified: LineRange::new(1, modified.len() + 1),
                inner: Some(vec![InnerChange {
                    original: whole(original),
                    modified: whole(modified),
                }]),
            }],
            hit_timeout: false,
        };
    }
    let deadline = Deadline::new(pace, options.max_computation_time);
    let consider_whitespace = !options.ignore_trim_whitespace;

    let mut ids = HashMap::new();
    let first = LineSequence {
        ids: line_ids(&mut ids, original),
        lines: original,
    };
    let second = LineSequence {
        ids: line_ids(&mut ids, modified),
        lines: modified,
    };

    let found = if first.len() + second.len() < 1700 {
        let score = |one: usize, other: usize| {
            if original[one] != modified[other] {
                0.99
            } else if modified[other].is_empty() {
                0.1
            } else {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a line has fewer characters than that"
                )]
                let length = modified[other].len() as f64;
                1.0 + libm::log(1.0 + length)
            }
        };
        dynamic_programming(&first, &second, &deadline, score).await
    } else {
        myers(&first, &second, &deadline).await
    };
    let mut hit_timeout = found.hit_timeout;
    let alignments = remove_short_lines_between(&first, optimize(&first, &second, found.diffs));

    let mut inner = Vec::new();
    let (mut first_done, mut second_done) = (0, 0);
    // One more round for the equal lines after the last difference.
    for diff in alignments.iter().map(Some).chain([None]) {
        let equal_lines = diff.map_or(original.len(), |diff| diff.first.start) - first_done;
        if consider_whitespace {
            for index in 0..equal_lines {
                let (one, other) = (first_done + index, second_done + index);
                if original.get(one) != modified.get(other) {
                    let line =
                        SequenceDiff::new(Span::new(one, one + 1), Span::new(other, other + 1));
                    hit_timeout |= refine(
                        original,
                        modified,
                        &line,
                        &deadline,
                        consider_whitespace,
                        &mut inner,
                    )
                    .await;
                }
            }
        }
        if let Some(diff) = diff {
            (first_done, second_done) = (diff.first.end, diff.second.end);
            hit_timeout |= refine(
                original,
                modified,
                diff,
                &deadline,
                consider_whitespace,
                &mut inner,
            )
            .await;
        }
    }
    LinesDiff {
        changes: group(&inner, original, modified),
        hit_timeout,
    }
}

/// Lines that are equal but for the space around them have the same number.
fn line_ids<'a>(ids: &mut HashMap<&'a [u16], u32>, lines: &'a [Vec<u16>]) -> Vec<u32> {
    let mut id_of = |line: &'a [u16]| {
        let next = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        *ids.entry(js_trim(line)).or_insert(next)
    };
    lines.iter().map(|line| id_of(line)).collect()
}

fn is_empty_text(lines: &[Vec<u16>]) -> bool {
    matches!(lines, [only] if only.is_empty())
}

fn whole(lines: &[Vec<u16>]) -> Range {
    Range::new(
        Position::new(1, 1),
        Position::new(lines.len(), lines.last().map_or(0, Vec::len) + 1),
    )
}

/// Finds the characters that differ in `diff`, and adds them to `inner`. Says whether the time ran out.
async fn refine<P: Pace>(
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    diff: &SequenceDiff,
    deadline: &Deadline<'_, P>,
    consider_whitespace: bool,
    inner: &mut Vec<InnerChange>,
) -> bool {
    let (first_range, second_range) = ranges_of(diff, original, modified);
    let first = CharSlice::new(original, first_range, consider_whitespace);
    let second = CharSlice::new(modified, second_range, consider_whitespace);
    let found = if first.len() + second.len() < 500 {
        dynamic_programming(&first, &second, deadline, |_, _| 1.0).await
    } else {
        myers(&first, &second, deadline).await
    };
    let diffs = optimize(&first, &second, found.diffs);
    let diffs = remove_short_matches(extend_to_words(&first, &second, diffs));
    let diffs = remove_short_text_between(&first, &second, diffs);
    inner.extend(diffs.iter().map(|diff| InnerChange {
        original: first.range(diff.first),
        modified: second.range(diff.second),
    }));
    found.hit_timeout
}

/// `toRangeMapping2`: whole lines as a range of characters. Where a side has no line after it, both sides take the
/// line end before them instead.
fn ranges_of(diff: &SequenceDiff, original: &[Vec<u16>], modified: &[Vec<u16>]) -> (Range, Range) {
    let starts = |span: Span| {
        Range::new(
            Position::new(span.start + 1, 1),
            Position::new(span.end + 1, 1),
        )
    };
    let end_of = |line: usize, lines: &[Vec<u16>]| {
        // Line 0 is the start of the text, and one past the last is its end.
        if line == 0 {
            return Position::new(1, 1);
        }
        let line = min(line, lines.len());
        Position::new(line, lines.get(line - 1).map_or(0, Vec::len) + 1)
    };
    if diff.first.end < original.len() && diff.second.end < modified.len() {
        return (starts(diff.first), starts(diff.second));
    }
    if !diff.first.is_empty() && !diff.second.is_empty() {
        let lines = |span: Span, lines: &[Vec<u16>]| {
            Range::new(Position::new(span.start + 1, 1), end_of(span.end, lines))
        };
        return (lines(diff.first, original), lines(diff.second, modified));
    }
    let ends = |span: Span, lines: &[Vec<u16>]| {
        Range::new(end_of(span.start, lines), end_of(span.end, lines))
    };
    (ends(diff.first, original), ends(diff.second, modified))
}

/// `lineRangeMappingFromRangeMappings`: the lines the ranges are in, with ranges that touch in one change.
fn group(inner: &[InnerChange], original: &[Vec<u16>], modified: &[Vec<u16>]) -> Vec<Change> {
    let mut changes: Vec<Change> = Vec::new();
    let mut last: Option<(LineRange, LineRange)> = None;
    for change in inner {
        let (first, second) = lines_of(change, original, modified);
        let touches = last.is_some_and(|(before, after)| {
            before.intersects_or_touches(&first) || after.intersects_or_touches(&second)
        });
        match changes.last_mut() {
            Some(open) if touches => {
                open.original = LineRange::new(
                    min(open.original.start, first.start),
                    first.end.max(open.original.end),
                );
                open.modified = LineRange::new(
                    min(open.modified.start, second.start),
                    second.end.max(open.modified.end),
                );
                open.inner.get_or_insert_default().push(*change);
            }
            _ => changes.push(Change {
                original: first,
                modified: second,
                inner: Some(vec![*change]),
            }),
        }
        last = Some((first, second));
    }
    changes
}

fn lines_of(
    change: &InnerChange,
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
) -> (LineRange, LineRange) {
    let (first, second) = (change.original, change.modified);
    let length = |lines: &[Vec<u16>], line: usize| {
        line.checked_sub(1)
            .and_then(|index| lines.get(index))
            .map_or(0, Vec::len)
    };
    // Both end at the start of a line, so that line did not change.
    let ends_before = second.end.column == 1
        && first.end.column == 1
        && first.start.line <= first.end.line
        && second.start.line <= second.end.line;
    let (first_end, second_end) = if ends_before {
        (first.end.line, second.end.line)
    } else {
        (first.end.line + 1, second.end.line + 1)
    };
    // Both start at the end of a line, so that line did not change either.
    let starts_after = second.start.column > length(modified, second.start.line)
        && first.start.column > length(original, first.start.line)
        && first.start.line < first_end
        && second.start.line < second_end;
    let skip = usize::from(starts_after);
    (
        LineRange::new(first.start.line + skip, first_end),
        LineRange::new(second.start.line + skip, second_end),
    )
}

/// The lines of a text, equal when they are equal but for the space around them.
pub(super) struct LineSequence<'a> {
    ids: Vec<u32>,
    pub lines: &'a [Vec<u16>],
}

impl Sequence for LineSequence<'_> {
    fn len(&self) -> usize {
        self.ids.len()
    }

    fn element(&self, offset: usize) -> u32 {
        self.ids[offset]
    }

    /// The less the lines around it are indented, the better.
    fn boundary_score(&self, offset: usize) -> i64 {
        let indentation = |line: Option<&Vec<u16>>| {
            line.map_or(0, |line| {
                line.iter()
                    .take_while(|unit| matches!(**unit, SPACE | TAB))
                    .count()
            })
        };
        let before = indentation(
            offset
                .checked_sub(1)
                .and_then(|index| self.lines.get(index)),
        );
        let after = indentation(self.lines.get(offset));
        1000 - i64::try_from(before + after).unwrap_or(i64::MAX)
    }

    fn is_strongly_equal(&self, one: usize, other: usize) -> bool {
        self.lines.get(one) == self.lines.get(other)
    }
}

/// The characters of a range of a text, with a line feed after each line but the last.
pub(super) struct CharSlice {
    start_line: usize,
    units: Vec<u16>,
    /// Where each line begins in `units`.
    line_offsets: Vec<usize>,
    /// The first line can begin in its middle.
    line_starts: Vec<usize>,
    /// How much space was cut off before each line.
    trimmed: Vec<usize>,
}

impl CharSlice {
    fn new(lines: &[Vec<u16>], range: Range, consider_whitespace: bool) -> Self {
        let count = range.end.line + 1 - range.start.line;
        let mut slice = Self {
            start_line: range.start.line,
            units: Vec::new(),
            line_offsets: vec![0],
            line_starts: Vec::with_capacity(count),
            trimmed: Vec::with_capacity(count),
        };
        for number in range.start.line..=range.end.line {
            let line = number
                .checked_sub(1)
                .and_then(|index| lines.get(index))
                .map_or(&[][..], Vec::as_slice);
            let start = if number == range.start.line {
                range.start.column - 1
            } else {
                0
            };
            let mut line = line.get(start..).unwrap_or_default();
            slice.line_starts.push(start);
            let mut cut = 0;
            if !consider_whitespace {
                let without_start = js_trim_start(line);
                cut = line.len() - without_start.len();
                line = js_trim_end(without_start);
            }
            slice.trimmed.push(cut);
            if number == range.end.line {
                let length = min(
                    (range.end.column - 1).saturating_sub(start + cut),
                    line.len(),
                );
                slice
                    .units
                    .extend_from_slice(line.get(..length).unwrap_or_default());
            } else {
                slice.units.extend_from_slice(line);
                slice.units.push(LINE_FEED);
                slice.line_offsets.push(slice.units.len());
            }
        }
        slice
    }

    pub fn text(&self, span: Span) -> &[u16] {
        self.units
            .get(span.start..min(span.end, self.units.len()))
            .unwrap_or_default()
    }

    fn position(&self, offset: usize, before_space: bool) -> Position {
        let index = self
            .line_offsets
            .partition_point(|start| *start <= offset)
            .saturating_sub(1);
        let in_line = offset - self.line_offsets[index];
        let cut = if in_line == 0 && before_space {
            0
        } else {
            self.trimmed[index]
        };
        Position::new(
            self.start_line + index,
            1 + self.line_starts[index] + in_line + cut,
        )
    }

    fn range(&self, span: Span) -> Range {
        let start = self.position(span.start, false);
        let end = self.position(span.end, true);
        if end < start {
            Range::new(end, end)
        } else {
            Range::new(start, end)
        }
    }

    /// The word that holds the character at `offset`.
    pub fn word_at(&self, offset: usize) -> Option<Span> {
        let is_word = |unit: &u16| {
            char::from_u32(u32::from(*unit))
                .is_some_and(|character| character.is_ascii_alphanumeric())
        };
        self.units.get(offset).filter(|unit| is_word(unit))?;
        let start = self.units[..offset]
            .iter()
            .rposition(|unit| !is_word(unit))
            .map_or(0, |before| before + 1);
        let end = self.units[offset..]
            .iter()
            .position(|unit| !is_word(unit))
            .map_or(self.units.len(), |length| offset + length);
        Some(Span::new(start, end))
    }

    pub fn count_lines(&self, span: Span) -> usize {
        self.position(span.end, false).line - self.position(span.start, false).line
    }

    pub fn whole_lines(&self, span: Span) -> Span {
        let after_start = self
            .line_offsets
            .partition_point(|start| *start <= span.start);
        let start = after_start
            .checked_sub(1)
            .map_or(0, |index| self.line_offsets[index]);
        let at_end = self.line_offsets.partition_point(|start| *start < span.end);
        Span::new(
            start,
            self.line_offsets
                .get(at_end)
                .copied()
                .unwrap_or(self.units.len()),
        )
    }
}

impl Sequence for CharSlice {
    fn len(&self) -> usize {
        self.units.len()
    }

    fn element(&self, offset: usize) -> u32 {
        u32::from(self.units[offset])
    }

    fn boundary_score(&self, offset: usize) -> i64 {
        let previous = Category::of(
            offset
                .checked_sub(1)
                .and_then(|before| self.units.get(before))
                .copied(),
        );
        let next = Category::of(self.units.get(offset).copied());
        if previous == Category::CarriageReturn && next == Category::LineFeed {
            return 0;
        }
        if previous == Category::LineFeed {
            return 150;
        }
        let mut score = previous.score() + next.score();
        if previous != next {
            score += 10;
            if previous == Category::Lower && next == Category::Upper {
                score += 1;
            }
        }
        score
    }

    fn is_strongly_equal(&self, one: usize, other: usize) -> bool {
        self.units.get(one) == self.units.get(other)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Lower,
    Upper,
    Digit,
    End,
    Other,
    Separator,
    Space,
    CarriageReturn,
    LineFeed,
}

impl Category {
    const fn of(unit: Option<u16>) -> Self {
        match unit {
            None => Self::End,
            Some(LINE_FEED) => Self::LineFeed,
            Some(CARRIAGE_RETURN) => Self::CarriageReturn,
            Some(SPACE | TAB) => Self::Space,
            Some(0x61..=0x7A) => Self::Lower,
            Some(0x41..=0x5A) => Self::Upper,
            Some(0x30..=0x39) => Self::Digit,
            Some(0x2C | 0x3B) => Self::Separator,
            Some(_) => Self::Other,
        }
    }

    const fn score(self) -> i64 {
        match self {
            Self::Lower | Self::Upper | Self::Digit => 0,
            Self::Other => 2,
            Self::Space => 3,
            Self::End | Self::CarriageReturn | Self::LineFeed => 10,
            Self::Separator => 30,
        }
    }
}
