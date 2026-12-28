//! `algorithms/diffAlgorithm.js`, `dynamicProgrammingDiffing.js` and `myersDiffAlgorithm.js`: the two ways the
//! `advanced` comparison finds what two sequences have in common.

use super::{Deadline, Pace};
use std::cmp::{max, min};

/// Offsets from 0, the last not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }

    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn join(&self, other: &Self) -> Self {
        Self::new(min(self.start, other.start), max(self.end, other.end))
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let (start, end) = (max(self.start, other.start), min(self.end, other.end));
        (start <= end).then_some(Self::new(start, end))
    }

    pub fn intersects(&self, other: &Self) -> bool {
        max(self.start, other.start) < min(self.end, other.end)
    }

    pub const fn shifted(&self, by: isize) -> Self {
        Self::new(
            self.start.saturating_add_signed(by),
            self.end.saturating_add_signed(by),
        )
    }
}

/// A place in both sequences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OffsetPair {
    pub first: usize,
    pub second: usize,
}

impl OffsetPair {
    pub const ZERO: Self = Self {
        first: 0,
        second: 0,
    };
    pub const MAX: Self = Self {
        first: usize::MAX,
        second: usize::MAX,
    };
}

/// A piece of the first sequence, and the piece of the second that stands in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SequenceDiff {
    pub first: Span,
    pub second: Span,
}

impl SequenceDiff {
    pub const fn new(first: Span, second: Span) -> Self {
        Self { first, second }
    }

    pub const fn between(start: OffsetPair, end: OffsetPair) -> Self {
        Self::new(
            Span::new(start.first, end.first),
            Span::new(start.second, end.second),
        )
    }

    /// The pieces that are equal, one before each difference and one after the last. Some are empty.
    pub fn invert(diffs: &[Self], first_length: usize) -> Vec<Self> {
        let mut last = OffsetPair::ZERO;
        let mut equal = Vec::with_capacity(diffs.len() + 1);
        for diff in diffs {
            equal.push(Self::between(last, diff.starts()));
            last = diff.ends();
        }
        let end = OffsetPair {
            first: first_length,
            second: (last.second + first_length).saturating_sub(last.first),
        };
        equal.push(Self::between(last, end));
        equal
    }

    pub const fn swap(&self) -> Self {
        Self::new(self.second, self.first)
    }

    pub fn join(&self, other: &Self) -> Self {
        Self::new(
            self.first.join(&other.first),
            self.second.join(&other.second),
        )
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        Some(Self::new(
            self.first.intersect(&other.first)?,
            self.second.intersect(&other.second)?,
        ))
    }

    pub const fn shifted(&self, by: isize) -> Self {
        Self::new(self.first.shifted(by), self.second.shifted(by))
    }

    pub const fn starts(&self) -> OffsetPair {
        OffsetPair {
            first: self.first.start,
            second: self.second.start,
        }
    }

    pub const fn ends(&self) -> OffsetPair {
        OffsetPair {
            first: self.first.end,
            second: self.second.end,
        }
    }
}

/// What the algorithms compare: lines, or the characters of some lines.
pub(super) trait Sequence {
    fn len(&self) -> usize;
    fn element(&self, offset: usize) -> u32;
    /// How good a place `offset` is for a difference to start or end at.
    fn boundary_score(&self, offset: usize) -> i64;
    fn is_strongly_equal(&self, one: usize, other: usize) -> bool;
}

pub(super) struct Found {
    pub diffs: Vec<SequenceDiff>,
    pub hit_timeout: bool,
}

impl Found {
    fn all(first: &impl Sequence, second: &impl Sequence, hit_timeout: bool) -> Self {
        Self {
            diffs: vec![SequenceDiff::new(
                Span::new(0, first.len()),
                Span::new(0, second.len()),
            )],
            hit_timeout,
        }
    }
}

const HORIZONTAL: u8 = 1;
const VERTICAL: u8 = 2;
const DIAGONAL: u8 = 3;

/// The longest common subsequence with a score for each match. It fills a table of both lengths, so it is for short
/// sequences.
pub(super) async fn dynamic_programming<P: Pace>(
    first: &impl Sequence,
    second: &impl Sequence,
    deadline: &Deadline<'_, P>,
    equality_score: impl Fn(usize, usize) -> f64,
) -> Found {
    let (width, height) = (first.len(), second.len());
    if width == 0 || height == 0 {
        return Found::all(first, second, false);
    }
    // One row of the table is one element of `first`.
    let mut scores = vec![0.0_f64; width * height];
    let mut directions = vec![0_u8; width * height];
    let mut runs = vec![0_u32; width * height];
    for one in 0..width {
        // The original looks at the clock for each cell.
        if !deadline.is_valid() {
            return Found::all(first, second, true);
        }
        deadline.pace.breathe().await;
        for other in 0..height {
            let cell = one * height + other;
            let horizontal = if one == 0 { 0.0 } else { scores[cell - height] };
            let vertical = if other == 0 { 0.0 } else { scores[cell - 1] };
            let diagonal_cell = (one > 0 && other > 0).then(|| cell - height - 1);
            let extended = if first.element(one) == second.element(other) {
                let mut score = diagonal_cell.map_or(0.0, |before| scores[before]);
                if let Some(before) = diagonal_cell
                    && directions[before] == DIAGONAL
                {
                    // Matches in a row are preferred.
                    score += f64::from(runs[before]);
                }
                score + equality_score(one, other)
            } else {
                -1.0
            };
            let best = horizontal.max(vertical).max(extended);
            #[expect(
                clippy::float_cmp,
                reason = "one of the three is the best, and the original asks which in this order"
            )]
            if best == extended {
                runs[cell] = diagonal_cell.map_or(0, |before| runs[before]) + 1;
                directions[cell] = DIAGONAL;
            } else if best == horizontal {
                directions[cell] = HORIZONTAL;
            } else {
                directions[cell] = VERTICAL;
            }
            scores[cell] = best;
        }
    }

    let mut diffs = Vec::new();
    let (mut last_first, mut last_second) = (width, height);
    // `one` and `other` are one more than the cell's place, so that 0 is past the start.
    let (mut one, mut other) = (width, height);
    let mut report = |one: usize, other: usize| {
        if one != last_first || other != last_second {
            diffs.push(SequenceDiff::new(
                Span::new(one, last_first),
                Span::new(other, last_second),
            ));
        }
        last_first = one.saturating_sub(1);
        last_second = other.saturating_sub(1);
    };
    while one > 0 && other > 0 {
        match directions[(one - 1) * height + other - 1] {
            DIAGONAL => {
                report(one, other);
                one -= 1;
                other -= 1;
            }
            HORIZONTAL => one -= 1,
            _ => other -= 1,
        }
    }
    report(0, 0);
    diffs.reverse();
    Found {
        diffs,
        hit_timeout: false,
    }
}

/// A list that also has places before 0.
struct BothWays<T> {
    positive: Vec<T>,
    negative: Vec<T>,
}

impl<T: Copy + Default> BothWays<T> {
    const fn new() -> Self {
        Self {
            positive: Vec::new(),
            negative: Vec::new(),
        }
    }

    /// The original reads `undefined` past the end of its list, for a diagonal it skipped. It then goes on with
    /// `NaN`, on a path that is never the shortest.
    fn get(&self, index: isize) -> T {
        let list = if index < 0 {
            &self.negative
        } else {
            &self.positive
        };
        list.get(Self::place(index)).copied().unwrap_or_default()
    }

    fn set(&mut self, index: isize, value: T) {
        let place = Self::place(index);
        let list = if index < 0 {
            &mut self.negative
        } else {
            &mut self.positive
        };
        if place >= list.len() {
            list.resize(place + 1, T::default());
        }
        list[place] = value;
    }

    const fn place(index: isize) -> usize {
        if index < 0 {
            index.unsigned_abs() - 1
        } else {
            index.unsigned_abs()
        }
    }
}

/// Matches in a row, and the ones before them on the same path.
struct Snake {
    before: Option<usize>,
    x: usize,
    y: usize,
    length: usize,
}

/// Myers' algorithm, whose time grows with the number of differences.
pub(super) async fn myers<P: Pace>(
    first: &impl Sequence,
    second: &impl Sequence,
    deadline: &Deadline<'_, P>,
) -> Found {
    let (width, height) = (first.len(), second.len());
    if width == 0 || height == 0 {
        return Found::all(first, second, false);
    }
    let after_snake = |mut x: usize, mut y: usize| {
        while x < width && y < height && first.element(x) == second.element(y) {
            x += 1;
            y += 1;
        }
        x
    };
    let (width_signed, height_signed) = (width.cast_signed(), height.cast_signed());
    let mut snakes: Vec<Snake> = Vec::new();
    // For each diagonal, how far the best path on it came, and its last snake.
    let mut reached: BothWays<isize> = BothWays::new();
    let mut paths: BothWays<Option<usize>> = BothWays::new();
    let start = after_snake(0, 0);
    reached.set(0, start.cast_signed());
    if start > 0 {
        snakes.push(Snake {
            before: None,
            x: 0,
            y: 0,
            length: start,
        });
        paths.set(0, Some(0));
    }
    let mut differences: isize = 0;
    let mut path = 'search: loop {
        differences += 1;
        if !deadline.is_valid() {
            return Found::all(first, second, true);
        }
        deadline.pace.breathe().await;
        let lower = -min(differences, height_signed + differences % 2);
        let upper = min(differences, width_signed + differences % 2);
        let mut diagonal = lower;
        while diagonal <= upper {
            let from_above = if diagonal == upper {
                -1
            } else {
                reached.get(diagonal + 1)
            };
            let from_left = if diagonal == lower {
                -1
            } else {
                reached.get(diagonal - 1) + 1
            };
            let x = min(max(from_above, from_left), width_signed);
            let y = x - diagonal;
            if y <= height_signed
                && let (Ok(from_x), Ok(from_y)) = (usize::try_from(x), usize::try_from(y))
            {
                let new_x = after_snake(from_x, from_y);
                reached.set(diagonal, new_x.cast_signed());
                let before = if x == from_above {
                    paths.get(diagonal + 1)
                } else {
                    paths.get(diagonal - 1)
                };
                let last = if new_x == from_x {
                    before
                } else {
                    snakes.push(Snake {
                        before,
                        x: from_x,
                        y: from_y,
                        length: new_x - from_x,
                    });
                    Some(snakes.len() - 1)
                };
                paths.set(diagonal, last);
                if new_x == width && new_x.cast_signed() - diagonal == height_signed {
                    break 'search last;
                }
            }
            diagonal += 2;
        }
    };

    let mut diffs = Vec::new();
    let (mut last_first, mut last_second) = (width, height);
    loop {
        let snake = path.and_then(|index| snakes.get(index));
        let (end_x, end_y) = snake.map_or((0, 0), |snake| {
            (snake.x + snake.length, snake.y + snake.length)
        });
        if end_x != last_first || end_y != last_second {
            diffs.push(SequenceDiff::new(
                Span::new(end_x, last_first),
                Span::new(end_y, last_second),
            ));
        }
        let Some(snake) = snake else { break };
        (last_first, last_second) = (snake.x, snake.y);
        path = snake.before;
    }
    diffs.reverse();
    Found {
        diffs,
        hit_timeout: false,
    }
}
