//! `heuristicSequenceOptimizations.js`: moves and joins differences until they read well.

use super::advanced::{CharSlice, LineSequence};
use super::algorithms::{OffsetPair, Sequence, SequenceDiff, Span};
use super::{is_js_space, js_trim};
use std::collections::VecDeque;

const LINE_FEED: u16 = 10;
const CARRIAGE_RETURN: u16 = 13;

pub(super) fn optimize(
    first: &impl Sequence,
    second: &impl Sequence,
    diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    // The original joins twice, because the second time sometimes finds more.
    let joined = join_by_shifting(first, second, diffs);
    let joined = join_by_shifting(first, second, joined);
    shift_to_boundaries(first, second, joined)
}

/// Moves insertions and deletions to the left and then to the right, and joins the ones that meet.
fn join_by_shifting(
    first: &impl Sequence,
    second: &impl Sequence,
    diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    let mut left: Vec<SequenceDiff> = Vec::with_capacity(diffs.len());
    for mut current in diffs {
        if let Some(previous) = left.last_mut()
            && (current.first.is_empty() || current.second.is_empty())
        {
            let length = current.first.start - previous.first.end;
            let shift = (1..=length)
                .take_while(|by| {
                    first.element(current.first.start - by) == first.element(current.first.end - by)
                        && second.element(current.second.start - by)
                            == second.element(current.second.end - by)
                })
                .count();
            if shift == length {
                *previous = SequenceDiff::new(
                    Span::new(previous.first.start, current.first.end - length),
                    Span::new(previous.second.start, current.second.end - length),
                );
                continue;
            }
            current = current.shifted(-shift.cast_signed());
        }
        left.push(current);
    }

    let mut right = Vec::with_capacity(left.len());
    for index in 0..left.len() {
        let mut current = left[index];
        if let Some(next) = left.get(index + 1).copied()
            && (current.first.is_empty() || current.second.is_empty())
        {
            let length = next.first.start - current.first.end;
            let shift = (0..length)
                .take_while(|by| {
                    first.is_strongly_equal(current.first.start + by, current.first.end + by)
                        && second
                            .is_strongly_equal(current.second.start + by, current.second.end + by)
                })
                .count();
            if shift == length {
                left[index + 1] = SequenceDiff::new(
                    Span::new(current.first.start + length, next.first.end),
                    Span::new(current.second.start + length, next.second.end),
                );
                continue;
            }
            current = current.shifted(shift.cast_signed());
        }
        right.push(current);
    }
    right
}

/// Moves insertions and deletions to where a word or a line begins or ends.
fn shift_to_boundaries(
    first: &impl Sequence,
    second: &impl Sequence,
    mut diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    for index in 0..diffs.len() {
        let previous = index.checked_sub(1).and_then(|before| diffs.get(before));
        let next = diffs.get(index + 1);
        let start = previous.map_or(OffsetPair::ZERO, |diff| OffsetPair {
            first: diff.first.end + 1,
            second: diff.second.end + 1,
        });
        let end = next.map_or(
            OffsetPair {
                first: first.len(),
                second: second.len(),
            },
            |diff| OffsetPair {
                first: diff.first.start.saturating_sub(1),
                second: diff.second.start.saturating_sub(1),
            },
        );
        let valid = SequenceDiff::between(start, end);
        let diff = diffs[index];
        if diff.first.is_empty() {
            diffs[index] = shift_one(diff, first, second, valid);
        } else if diff.second.is_empty() {
            diffs[index] = shift_one(diff.swap(), second, first, valid.swap()).swap();
        }
    }
    diffs
}

fn shift_one(
    diff: SequenceDiff,
    first: &impl Sequence,
    second: &impl Sequence,
    valid: SequenceDiff,
) -> SequenceDiff {
    const MOST: usize = 100;
    let mut before = 1;
    while diff.first.start >= valid.first.start + before
        && diff.second.start >= valid.second.start + before
        && second.is_strongly_equal(diff.second.start - before, diff.second.end - before)
        && before < MOST
    {
        before += 1;
    }
    before -= 1;
    let mut after = 0;
    while diff.first.start + after < valid.first.end
        && diff.second.end + after < valid.second.end
        && second.is_strongly_equal(diff.second.start + after, diff.second.end + after)
        && after < MOST
    {
        after += 1;
    }
    if before == 0 && after == 0 {
        return diff;
    }
    let mut best = 0;
    let mut best_score = -1;
    for by in -before.cast_signed()..=after.cast_signed() {
        let moved = diff.shifted(by);
        let score = first.boundary_score(moved.first.start)
            + second.boundary_score(moved.second.start)
            + second.boundary_score(moved.second.end);
        if score > best_score {
            best_score = score;
            best = by;
        }
    }
    diff.shifted(best)
}

/// Joins differences with no more than two characters between them.
pub(super) fn remove_short_matches(diffs: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    let mut result: Vec<SequenceDiff> = Vec::with_capacity(diffs.len());
    for diff in diffs {
        match result.last_mut() {
            Some(last)
                if diff.first.start - last.first.end <= 2
                    || diff.second.start - last.second.end <= 2 =>
            {
                *last = last.join(&diff)
            }
            _ => result.push(diff),
        }
    }
    result
}

/// Marks a whole word when most of it changed. `find_word` gives the word at a character.
pub(super) fn extend_to_words(
    first: &CharSlice,
    second: &CharSlice,
    diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    let mut equal: VecDeque<SequenceDiff> = SequenceDiff::invert(&diffs, first.len()).into();
    let mut additional = Vec::new();
    let mut last = OffsetPair::ZERO;
    while let Some(next) = equal.pop_front() {
        if next.first.is_empty() {
            continue;
        }
        let (starts, ends) = (next.starts(), next.ends());
        scan_word(
            first,
            second,
            starts,
            &next,
            &mut equal,
            &mut additional,
            &mut last,
        );
        // The equal piece is not empty, so the character before its end is equal too.
        let before_end = OffsetPair {
            first: ends.first - 1,
            second: ends.second - 1,
        };
        scan_word(
            first,
            second,
            before_end,
            &next,
            &mut equal,
            &mut additional,
            &mut last,
        );
    }
    merge(diffs, additional)
}

fn scan_word(
    first: &CharSlice,
    second: &CharSlice,
    at: OffsetPair,
    mapping: &SequenceDiff,
    equal: &mut VecDeque<SequenceDiff>,
    additional: &mut Vec<SequenceDiff>,
    last: &mut OffsetPair,
) {
    if at.first < last.first || at.second < last.second {
        return;
    }
    let (Some(first_word), Some(second_word)) =
        (first.word_at(at.first), second.word_at(at.second))
    else {
        return;
    };
    let mut word = SequenceDiff::new(first_word, second_word);
    let shared = |word: &SequenceDiff, mapping: &SequenceDiff| {
        word.intersect(mapping)
            .map_or(0, |part| part.first.len() + part.second.len())
    };
    let mut equal_length = shared(&word, mapping);
    while let Some(next) = equal.front().copied() {
        let meets = next.first.intersects(&word.first) || next.second.intersects(&word.second);
        // It starts with the same character in both texts, so it starts in a word in both or in none.
        let words = first
            .word_at(next.first.start)
            .zip(second.word_at(next.second.start));
        let Some((first_word, second_word)) = words.filter(|_| meets) else {
            break;
        };
        let other = SequenceDiff::new(first_word, second_word);
        equal_length += shared(&other, &next);
        word = word.join(&other);
        if word.first.end < next.first.end {
            break;
        }
        equal.pop_front();
    }
    // Less than two thirds of the word is equal.
    if equal_length * 3 < (word.first.len() + word.second.len()) * 2 {
        additional.push(word);
    }
    *last = word.ends();
}

fn merge(one: Vec<SequenceDiff>, other: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    let mut result: Vec<SequenceDiff> = Vec::with_capacity(one.len() + other.len());
    let (mut one, mut other) = (one.into_iter().peekable(), other.into_iter().peekable());
    loop {
        let from_one = match (one.peek(), other.peek()) {
            (Some(left), Some(right)) => left.first.start < right.first.start,
            (left, _) => left.is_some(),
        };
        let Some(next) = (if from_one { one.next() } else { other.next() }) else {
            return result;
        };
        match result.last_mut() {
            Some(last) if last.first.end >= next.first.start => *last = last.join(&next),
            _ => result.push(next),
        }
    }
}

/// Joins neighbors for as long as `should_join` says so, ten times over at most.
fn join_neighbors(
    diffs: Vec<SequenceDiff>,
    should_join: impl Fn(&SequenceDiff, &SequenceDiff) -> bool,
) -> Vec<SequenceDiff> {
    let mut diffs = diffs;
    for _ in 0..=10 {
        let mut joined = false;
        let mut result: Vec<SequenceDiff> = Vec::with_capacity(diffs.len());
        for diff in diffs {
            match result.last_mut() {
                Some(last) if should_join(last, &diff) => {
                    joined = true;
                    *last = last.join(&diff);
                }
                _ => result.push(diff),
            }
        }
        diffs = result;
        if !joined {
            break;
        }
    }
    diffs
}

/// Joins two differences when the equal lines between them hold next to nothing.
pub(super) fn remove_short_lines_between(
    first: &LineSequence<'_>,
    diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    join_neighbors(diffs, |before, after| {
        // The original joins the lines with a line feed, which is a space to it, and counts what is no space.
        let lines = first
            .lines
            .get(before.first.end..after.first.start)
            .unwrap_or_default();
        let characters = lines
            .iter()
            .flatten()
            .filter(|unit| !is_js_space(**unit))
            .count();
        characters <= 4
            && (before.first.len() + before.second.len() > 5
                || after.first.len() + after.second.len() > 5)
    })
}

/// Joins two long differences when only a few characters between them are equal, and takes in the last few
/// characters of a line that changed almost whole.
pub(super) fn remove_short_text_between(
    first: &CharSlice,
    second: &CharSlice,
    diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    const MOST: f64 = 130.0;
    let size = |slice: &CharSlice, span: Span| {
        #[expect(clippy::cast_precision_loss, reason = "capped at 130")]
        let size = (slice.count_lines(span) * 40 + span.len()) as f64;
        libm::pow(size.min(MOST), 1.5)
    };
    let weight =
        |diff: &SequenceDiff| libm::pow(size(first, diff.first) + size(second, diff.second), 1.5);
    let limit = libm::pow(libm::pow(MOST, 1.5), 1.5) * 1.3;
    let diffs = join_neighbors(diffs, |before, after| {
        let between = Span::new(before.first.end, after.first.start);
        if first.count_lines(between) > 5 || between.len() > 500 {
            return false;
        }
        let text = js_trim(first.text(between));
        if text.len() > 20
            || text
                .iter()
                .any(|unit| matches!(*unit, LINE_FEED | CARRIAGE_RETURN))
        {
            return false;
        }
        weight(before) + weight(after) > limit
    });

    let mut result: Vec<SequenceDiff> = Vec::with_capacity(diffs.len());
    for (index, current) in diffs.iter().enumerate() {
        let is_rest = |text: &[u16]| {
            !text.is_empty()
                && js_trim(text).len() <= 3
                && current.first.len() + current.second.len() > 100
        };
        let mut extended = *current;
        let lines = first.whole_lines(current.first);
        let prefix = first.text(Span::new(lines.start, current.first.start));
        if is_rest(prefix) {
            extended.first.start = extended.first.start.saturating_sub(prefix.len());
            extended.second.start = extended.second.start.saturating_sub(prefix.len());
        }
        let suffix = first.text(Span::new(current.first.end, lines.end));
        if is_rest(suffix) {
            extended.first.end += suffix.len();
            extended.second.end += suffix.len();
        }
        let start = index
            .checked_sub(1)
            .and_then(|before| diffs.get(before))
            .map_or(OffsetPair::ZERO, SequenceDiff::ends);
        let end = diffs
            .get(index + 1)
            .map_or(OffsetPair::MAX, SequenceDiff::starts);
        let extended = extended
            .intersect(&SequenceDiff::between(start, end))
            .unwrap_or(*current);
        match result.last_mut() {
            Some(last) if extended.starts() == last.ends() => *last = last.join(&extended),
            _ => result.push(extended),
        }
    }
    result
}
