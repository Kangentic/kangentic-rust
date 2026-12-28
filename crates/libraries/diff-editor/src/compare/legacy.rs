//! `legacyLinesDiffComputer.js`: the older comparison, which looks into the lines of a change only when there are
//! fewer than 20 on each side.

use super::lcs::{Lcs, Lines, Piece, Side};
use super::{CompareOptions, Deadline, Pace};
use crate::ranges::{Change, InnerChange, LineRange, LinesDiff, Position, Range};
use std::cmp::min;
use std::collections::HashMap;

const LINE_FEED: u16 = 10;

pub(super) async fn compare<P: Pace>(
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    options: CompareOptions,
    pace: &P,
) -> LinesDiff {
    let limit = options.max_computation_time;
    let line_deadline = Deadline::new(pace, limit);
    let char_deadline = Deadline::new(pace, limit.min(5000.0));
    let is_empty = |lines: &[Vec<u16>]| matches!(lines, [only] if only.is_empty());
    if is_empty(original) || is_empty(modified) {
        let changes = if is_empty(original) && is_empty(modified) {
            Vec::new()
        } else {
            vec![all(original.len(), modified.len())]
        };
        return LinesDiff {
            changes,
            hit_timeout: false,
        };
    }

    let mut ids = HashMap::new();
    let lines = Lcs {
        original: line_side(&mut ids, original),
        modified: line_side(&mut ids, modified),
        deadline: &line_deadline,
    };
    let (pieces, hit_timeout) = lines.compute().await;
    let ignore = options.ignore_trim_whitespace;
    let mut found = Found {
        changes: Vec::new(),
    };
    // The lines are compared without the space around them. When that counts too, the lines between two changes
    // are looked at once more.
    let (mut first, mut second) = (0, 0);
    for next in pieces.iter().map(Some).chain([None]) {
        if !ignore {
            let first_stop = next.map_or(original.len(), |next| index(next.original_start));
            let second_stop = next.map_or(modified.len(), |next| index(next.modified_start));
            while first < first_stop && second < second_stop {
                if original[first] != modified[second] {
                    found.add_space_changes(first, &original[first], second, &modified[second]);
                }
                first += 1;
                second += 1;
            }
        }
        if let Some(next) = next {
            let inner = characters(original, modified, next, ignore, &char_deadline).await;
            found.changes.push(line_change(next, inner));
            first += index(next.original_length);
            second += index(next.modified_length);
        }
    }
    LinesDiff {
        changes: join_touching(found.changes),
        hit_timeout,
    }
}

fn all(original_lines: usize, modified_lines: usize) -> Change {
    Change {
        original: LineRange::new(1, original_lines + 1),
        modified: LineRange::new(1, modified_lines + 1),
        inner: None,
    }
}

fn index(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn is_blank(unit: u16) -> bool {
    matches!(unit, 32 | 9)
}

/// Where the text of a line begins and ends, with spaces and tabs left out. A line of only those has neither, and
/// both are its start.
fn text_of(line: &[u16]) -> (usize, usize) {
    let start = line.iter().position(|unit| !is_blank(*unit)).unwrap_or(0);
    let end = line
        .iter()
        .rposition(|unit| !is_blank(*unit))
        .map_or(0, |last| last + 1);
    (start, end)
}

fn line_side<'a>(ids: &mut HashMap<&'a [u16], u32>, lines: &'a [Vec<u16>]) -> Side<'a> {
    let trimmed: Vec<&[u16]> = lines
        .iter()
        .map(|line| {
            let (start, end) = text_of(line);
            &line[start..end]
        })
        .collect();
    let mut elements = Vec::with_capacity(lines.len());
    for line in &trimmed {
        let next = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        elements.push(*ids.entry(*line).or_insert(next));
    }
    Side {
        elements,
        lines: Some(Lines {
            trimmed,
            whole: lines,
        }),
    }
}

fn line_change(piece: &Piece, inner: Option<Vec<InnerChange>>) -> Change {
    let lines =
        |start: i64, length: i64| LineRange::new(index(start) + 1, index(start + length) + 1);
    Change {
        original: lines(piece.original_start, piece.original_length),
        modified: lines(piece.modified_start, piece.modified_length),
        inner,
    }
}

/// The characters of some lines, and where each stands.
#[derive(Default)]
struct Characters {
    units: Vec<u16>,
    places: Vec<Position>,
}

impl Characters {
    fn new(lines: &[Vec<u16>], start: usize, end: usize, ignore_trim_whitespace: bool) -> Self {
        let mut characters = Self::default();
        for (at, line) in lines.iter().enumerate().take(end).skip(start) {
            let (from, to) = if ignore_trim_whitespace {
                text_of(line)
            } else {
                (0, line.len())
            };
            for (column, unit) in line.iter().enumerate().take(to).skip(from) {
                characters.units.push(*unit);
                characters.places.push(Position::new(at + 1, column + 1));
            }
            if !ignore_trim_whitespace && at + 1 < end {
                characters.units.push(LINE_FEED);
                characters
                    .places
                    .push(Position::new(at + 1, line.len() + 1));
            }
        }
        characters
    }

    /// Before the character. Past the last one it is where that one ends.
    fn start(&self, at: usize) -> Position {
        match self.places.get(at) {
            Some(place) => *place,
            None => at
                .checked_sub(1)
                .map_or(Position::new(1, 1), |last| self.end(last)),
        }
    }

    fn end(&self, at: usize) -> Position {
        let place = self.places.get(at).copied().unwrap_or(Position::new(1, 1));
        if self.units.get(at) == Some(&LINE_FEED) {
            Position::new(place.line + 1, 1)
        } else {
            Position::new(place.line, place.column + 1)
        }
    }

    /// `length` characters from `start` on. For none, the original takes the end of the character before, which can
    /// lie on another line than the start. A range turns the two around.
    fn range(&self, start: i64, length: i64) -> Range {
        let last = start + length - 1;
        let end = if last < 0 {
            self.start(0)
        } else {
            self.end(index(last))
        };
        Range::new(self.start(index(start)), end)
    }

    fn side(&self) -> Side<'static> {
        Side {
            elements: self.units.iter().map(|unit| u32::from(*unit)).collect(),
            lines: None,
        }
    }
}

/// What differs inside the lines of `piece`. `None` when it is too long, a side is empty or the time is up.
async fn characters<P: Pace>(
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    piece: &Piece,
    ignore_trim_whitespace: bool,
    deadline: &Deadline<'_, P>,
) -> Option<Vec<InnerChange>> {
    let is_short = |length: i64| length > 0 && length < 20;
    if !is_short(piece.original_length) || !is_short(piece.modified_length) || !deadline.is_valid()
    {
        return None;
    }
    let first = Characters::new(
        original,
        index(piece.original_start),
        index(piece.original_end()),
        ignore_trim_whitespace,
    );
    let second = Characters::new(
        modified,
        index(piece.modified_start),
        index(piece.modified_end()),
        ignore_trim_whitespace,
    );
    if first.units.is_empty() || second.units.is_empty() {
        return None;
    }
    let (pieces, _) = Lcs {
        original: first.side(),
        modified: second.side(),
        deadline,
    }
    .compute()
    .await;
    let joined = join_close(pieces);
    let ranges = joined.iter().map(|piece| InnerChange {
        original: first.range(piece.original_start, piece.original_length),
        modified: second.range(piece.modified_start, piece.modified_length),
    });
    Some(ranges.collect())
}

/// Joins differences with fewer than three equal characters between them.
fn join_close(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut result: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match result.last_mut() {
            Some(last)
                if min(
                    piece.original_start - last.original_end(),
                    piece.modified_start - last.modified_end(),
                ) < 3 =>
            {
                last.original_length = piece.original_end() - last.original_start;
                last.modified_length = piece.modified_end() - last.modified_start;
            }
            _ => result.push(piece),
        }
    }
    result
}

struct Found {
    changes: Vec<Change>,
}

impl Found {
    /// Two lines that differ only in the space around their text. Lines count from 0 here, and columns from 1.
    fn add_space_changes(
        &mut self,
        first_index: usize,
        first: &[u16],
        second_index: usize,
        second: &[u16],
    ) {
        let column = |place: usize| place + 1;
        let (first_text, second_text) = (text_of(first), text_of(second));

        let (mut first_start, mut second_start) = (first_text.0, second_text.0);
        while first_start > 0
            && second_start > 0
            && first[first_start - 1] == second[second_start - 1]
        {
            first_start -= 1;
            second_start -= 1;
        }
        if first_start > 0 || second_start > 0 {
            self.add_space_change(
                (first_index + 1, 1, column(first_start)),
                (second_index + 1, 1, column(second_start)),
            );
        }

        let (mut first_end, mut second_end) = (first_text.1, second_text.1);
        // Kept as it is in the original: both characters come from the first line.
        while first_end < first.len()
            && second_end < second.len()
            && first.get(first_end) == first.get(second_end)
        {
            first_end += 1;
            second_end += 1;
        }
        if first_end < first.len() || second_end < second.len() {
            self.add_space_change(
                (first_index + 1, column(first_end), column(first.len())),
                (second_index + 1, column(second_end), column(second.len())),
            );
        }
    }

    /// Each side is a line, and the columns the space goes from and to. It joins the change before it when that
    /// ends on this line or the one above.
    fn add_space_change(&mut self, first: (usize, usize, usize), second: (usize, usize, usize)) {
        let range = |(line, start, end): (usize, usize, usize)| {
            Range::new(Position::new(line, start), Position::new(line, end))
        };
        let inner = InnerChange {
            original: range(first),
            modified: range(second),
        };
        if let Some(last) = self.changes.last_mut()
            && !last.original.is_empty()
            && !last.modified.is_empty()
        {
            let on_this_line =
                last.original.end == first.0 + 1 && last.modified.end == second.0 + 1;
            let on_the_line_above = last.original.end == first.0 && last.modified.end == second.0;
            if on_this_line || on_the_line_above {
                last.original.end = first.0 + 1;
                last.modified.end = second.0 + 1;
                if let Some(changes) = &mut last.inner {
                    changes.push(inner);
                }
                return;
            }
        }
        self.changes.push(Change {
            original: LineRange::new(first.0, first.0 + 1),
            modified: LineRange::new(second.0, second.0 + 1),
            inner: Some(vec![inner]),
        });
    }
}

fn join_touching(changes: Vec<Change>) -> Vec<Change> {
    let mut result: Vec<Change> = Vec::with_capacity(changes.len());
    for change in changes {
        match result.last_mut() {
            Some(last)
                if last.modified.end == change.modified.start
                    || last.original.end == change.original.start =>
            {
                last.original = last.original.join(&change.original);
                last.modified = last.modified.join(&change.modified);
                last.inner = last
                    .inner
                    .take()
                    .zip(change.inner)
                    .map(|(mut before, mut after)| {
                        before.append(&mut after);
                        before
                    });
            }
            _ => result.push(change),
        }
    }
    result
}
