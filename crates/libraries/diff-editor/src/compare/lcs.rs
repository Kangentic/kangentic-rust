//! `base/common/diff/diff.js`: the longest common subsequence from both ends at once, in linear space. The `legacy`
//! comparison uses it for lines and for characters.

use super::{Deadline, Pace, is_js_space};
use std::cmp::{max, min};
use std::pin::Pin;

/// How many steps of the search are kept, to walk back over them.
const MOST_HISTORY: i64 = 1447;
const FAR: i64 = 1 << 30;

/// Elements of the original and the elements that took their place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub original_start: i64,
    pub original_length: i64,
    pub modified_start: i64,
    pub modified_length: i64,
}

impl Piece {
    const fn new(
        original_start: i64,
        original_length: i64,
        modified_start: i64,
        modified_length: i64,
    ) -> Self {
        Self {
            original_start,
            original_length,
            modified_start,
            modified_length,
        }
    }

    pub const fn original_end(&self) -> i64 {
        self.original_start + self.original_length
    }

    pub const fn modified_end(&self) -> i64 {
        self.modified_start + self.modified_length
    }
}

/// One of the two sides. Equal elements have equal numbers.
pub(super) struct Side<'a> {
    pub elements: Vec<u32>,
    /// The texts, where the elements are lines.
    pub lines: Option<Lines<'a>>,
}

pub(super) struct Lines<'a> {
    /// As compared, without the space around them.
    pub trimmed: Vec<&'a [u16]>,
    pub whole: &'a [Vec<u16>],
}

impl Side<'_> {
    const fn len(&self) -> i64 {
        self.elements.len().cast_signed() as i64
    }

    fn get(&self, index: i64) -> Option<u32> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.elements.get(index))
            .copied()
    }

    fn equal(&self, one: i64, other: i64) -> bool {
        self.get(one) == self.get(other)
    }

    fn whole(&self, index: i64) -> Option<&Vec<u16>> {
        self.lines
            .as_ref()
            .and_then(|lines| lines.whole.get(usize::try_from(index).ok()?))
    }

    fn trimmed(&self, index: i64) -> Option<&[u16]> {
        self.lines
            .as_ref()
            .and_then(|lines| lines.trimmed.get(usize::try_from(index).ok()?))
            .copied()
    }

    /// The first and the last element, and an empty line.
    fn is_boundary(&self, index: i64) -> bool {
        index <= 0
            || index >= self.len() - 1
            || self
                .trimmed(index)
                .is_some_and(|line| line.iter().all(|unit| is_js_space(*unit)))
    }

    fn is_region_boundary(&self, start: i64, length: i64) -> bool {
        self.is_boundary(start)
            || self.is_boundary(start - 1)
            || (length > 0
                && (self.is_boundary(start + length - 1) || self.is_boundary(start + length)))
    }
}

pub(super) struct Lcs<'a, P> {
    pub original: Side<'a>,
    pub modified: Side<'a>,
    pub deadline: &'a Deadline<'a, P>,
}

/// A piece of both sides. The ends are included.
#[derive(Clone, Copy)]
struct Bounds {
    original_start: i64,
    original_end: i64,
    modified_start: i64,
    modified_end: i64,
}

/// What a search over [`Bounds`] came to.
enum Middle {
    /// The differences, whole.
    Pieces(Vec<Piece>),
    /// A place that both halves can be searched from.
    At(i64, i64),
}

/// How far each diagonal came after a step, from one of the two ends.
struct Step {
    base: i64,
    points: Vec<i32>,
}

fn point(points: &[i32], index: i64) -> i64 {
    let index = usize::try_from(index).ok();
    let point = index.and_then(|index| points.get(index));
    point.copied().unwrap_or(0).into()
}

/// An offset in a text or a number of diagonals. None comes near what this holds.
fn narrow(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The diagonals `start..=end` of `points`, one place further on, as the original keeps them.
fn step(points: &[i32], start: i64, end: i64, base: i64) -> Step {
    let place = |diagonal: i64| usize::try_from(diagonal).unwrap_or(0);
    let own = points.get(place(start)..place(end + 1)).unwrap_or_default();
    let mut kept = Vec::with_capacity(own.len() + 1);
    kept.push(0);
    kept.extend_from_slice(own);
    Step {
        base: base - start + 1,
        points: kept,
    }
}

/// One step of the search from one end. A long text takes millions of looks at a diagonal, so this is all they do.
struct Advance<'s> {
    originals: &'s [u32],
    modifieds: &'s [u32],
    /// The first and the last diagonal of the step. It takes every second one.
    diagonals: (i64, i64),
    /// What the place in the original text and the diagonal add up to the place in the other one with.
    shift: i64,
    /// Where the text ends in the direction of the search, in both.
    stop: (i64, i64),
    /// How far the search from the other end came, and the first and the last diagonal to look for it on.
    other: &'s [i32],
    meets: Option<(i64, i64)>,
}

/// Where the two searches met: the place, and where the path came onto that diagonal in the original text.
struct Met {
    at: (i64, i64),
    before: i64,
    other: i64,
}

impl Advance<'_> {
    fn met(&self, points: &mut [i32], is_forward: bool) -> Option<Met> {
        if is_forward {
            self.go::<true>(points)
        } else {
            self.go::<false>(points)
        }
    }

    #[inline(never)]
    fn go<const IS_FORWARD: bool>(&self, points: &mut [i32]) -> Option<Met> {
        let place = |value: i32| usize::try_from(value).unwrap_or(usize::MAX);
        let (first, last) = (narrow(self.diagonals.0), narrow(self.diagonals.1));
        let (original_stop, modified_stop) = (narrow(self.stop.0), narrow(self.stop.1));
        let (meets_from, meets_to) = self
            .meets
            .map_or((1, 0), |(from, to)| (narrow(from), narrow(to)));
        let shift = narrow(self.shift);
        let mut diagonal = first;
        while diagonal <= last {
            let get = |diagonal: i32| points.get(place(diagonal)).copied().unwrap_or(0);
            let (below, above) = (get(diagonal - 1), get(diagonal + 1));
            let (from_below, from_above) = if IS_FORWARD {
                (below + 1, above)
            } else {
                (below, above - 1)
            };
            let mut original = if diagonal == first {
                from_above
            } else if diagonal == last {
                from_below
            } else if IS_FORWARD {
                max(from_below, from_above)
            } else {
                min(from_below, from_above)
            };
            let mut modified = original - diagonal + shift;
            let before = original;
            // From the start the places are of the last element taken, and from the end of the next one to take.
            let ahead = i32::from(IS_FORWARD);
            let is_inside = |original: i32, modified: i32| {
                if IS_FORWARD {
                    original < original_stop && modified < modified_stop
                } else {
                    original > original_stop && modified > modified_stop
                }
            };
            while is_inside(original, modified)
                && self.originals.get(place(original + ahead))
                    == self.modifieds.get(place(modified + ahead))
            {
                let by = if IS_FORWARD { 1 } else { -1 };
                original += by;
                modified += by;
            }
            if let Some(point) = points.get_mut(place(diagonal)) {
                *point = original;
            }
            if meets_from <= diagonal && diagonal <= meets_to {
                let other = self.other.get(place(diagonal)).copied().unwrap_or(0);
                if (IS_FORWARD && original >= other) || (!IS_FORWARD && original <= other) {
                    return Some(Met {
                        at: (original.into(), modified.into()),
                        before: before.into(),
                        other: other.into(),
                    });
                }
            }
            diagonal += 2;
        }
        None
    }
}

/// The place that the step just taken from the start came furthest to in both texts together, and the first of those.
fn furthest(points: &[i32], (start, end): (i64, i64), shift: i64) -> (i64, i64) {
    let mut furthest = (0, 0);
    let mut diagonal = start;
    while diagonal <= end {
        let original = point(points, diagonal);
        let modified = original - diagonal + shift;
        if original + modified > furthest.0 + furthest.1 {
            furthest = (original, modified);
        }
        diagonal += 2;
    }
    furthest
}

/// The search from one end, as the walk back needs it.
struct Search<'s> {
    base: i64,
    start: i64,
    end: i64,
    offset: i64,
    points: &'s [i32],
    history: &'s [Step],
}

impl<P: Pace> Lcs<'_, P> {
    /// The differences, and whether the time ran out.
    pub async fn compute(&self) -> (Vec<Piece>, bool) {
        let mut quit = false;
        let bounds = Bounds {
            original_start: 0,
            original_end: self.original.len() - 1,
            modified_start: 0,
            modified_end: self.modified.len() - 1,
        };
        let pieces = self.differences(bounds, &mut quit).await;
        (self.prettify(pieces), quit)
    }

    fn equal(&self, original: i64, modified: i64) -> bool {
        self.original.get(original) == self.modified.get(modified)
    }

    fn strictly_equal(&self, original: i64, modified: i64) -> bool {
        self.equal(original, modified)
            && self.original.whole(original) == self.modified.whole(modified)
    }

    fn differences<'f>(
        &'f self,
        mut bounds: Bounds,
        quit: &'f mut bool,
    ) -> Pin<Box<dyn Future<Output = Vec<Piece>> + 'f>> {
        Box::pin(async move {
            *quit = false;
            while bounds.original_start <= bounds.original_end
                && bounds.modified_start <= bounds.modified_end
                && self.equal(bounds.original_start, bounds.modified_start)
            {
                bounds.original_start += 1;
                bounds.modified_start += 1;
            }
            while bounds.original_end >= bounds.original_start
                && bounds.modified_end >= bounds.modified_start
                && self.equal(bounds.original_end, bounds.modified_end)
            {
                bounds.original_end -= 1;
                bounds.modified_end -= 1;
            }
            let Bounds {
                original_start,
                original_end,
                modified_start,
                modified_end,
            } = bounds;
            let whole = Piece::new(
                original_start,
                original_end - original_start + 1,
                modified_start,
                modified_end - modified_start + 1,
            );
            if whole.original_length <= 0 || whole.modified_length <= 0 {
                return if whole.original_length > 0 || whole.modified_length > 0 {
                    vec![whole]
                } else {
                    Vec::new()
                };
            }
            match self.middle(bounds, quit).await {
                Middle::Pieces(pieces) => pieces,
                Middle::At(original, modified) => {
                    let left = self
                        .differences(
                            Bounds {
                                original_end: original,
                                modified_end: modified,
                                ..bounds
                            },
                            quit,
                        )
                        .await;
                    let right = if *quit {
                        vec![Piece::new(
                            original + 1,
                            original_end - original,
                            modified + 1,
                            modified_end - modified,
                        )]
                    } else {
                        self.differences(
                            Bounds {
                                original_start: original + 1,
                                modified_start: modified + 1,
                                ..bounds
                            },
                            quit,
                        )
                        .await
                    };
                    concatenate(left, right)
                }
            }
        })
    }

    async fn middle(&self, bounds: Bounds, quit: &mut bool) -> Middle {
        // The start is the place before the first element.
        let (original_start, modified_start) =
            (bounds.original_start - 1, bounds.modified_start - 1);
        let (original_end, modified_end) = (bounds.original_end, bounds.modified_end);
        let most = (original_end - original_start) + (modified_end - modified_start);
        let diagonals = most + 1;
        let size = usize::try_from(diagonals).unwrap_or(0);
        let mut forward = vec![0_i32; size];
        let mut reverse = vec![0_i32; size];
        let forward_base = modified_end - modified_start;
        let reverse_base = original_end - original_start;
        let forward_offset = original_start - modified_start;
        let reverse_offset = original_end - modified_end;
        let is_even = (reverse_base - forward_base) % 2 == 0;
        for (points, base, place) in [
            (&mut forward, forward_base, original_start),
            (&mut reverse, reverse_base, original_end),
        ] {
            let point = usize::try_from(base)
                .ok()
                .and_then(|base| points.get_mut(base));
            if let Some(point) = point {
                *point = narrow(place);
            }
        }
        let (originals, modifieds) = (&self.original.elements[..], &self.modified.elements[..]);
        let mut forward_history: Vec<Step> = Vec::new();
        let mut reverse_history: Vec<Step> = Vec::new();
        *quit = false;
        // The ends of the last step, for the walk back.
        let (mut forward_start, mut forward_end, mut reverse_start, mut reverse_end) = (0, 0, 0, 0);
        let mut middle = (0, 0);

        'search: for count in 1..=most / 2 + 1 {
            self.deadline.pace.breathe().await;
            forward_start = clip(forward_base - count, count, forward_base, diagonals);
            forward_end = clip(forward_base + count, count, forward_base, diagonals);
            let from_start = Advance {
                originals,
                modifieds,
                diagonals: (forward_start, forward_end),
                shift: forward_base - forward_offset,
                stop: (original_end, modified_end),
                other: &reverse,
                meets: (!is_even).then_some((reverse_base - count + 1, reverse_base + count - 1)),
            };
            if let Some(met) = from_start.met(&mut forward, true) {
                middle = met.at;
                if met.before <= met.other && count <= MOST_HISTORY + 1 {
                    break 'search;
                }
                return Middle::At(middle.0, middle.1);
            }

            if !self.deadline.is_valid() {
                *quit = true;
                let step = (forward_start, forward_end);
                middle = furthest(&forward, step, forward_base - forward_offset);
                // Twice the length of the longest match so far.
                let matched = (middle.0 - original_start) + (middle.1 - modified_start) - count;
                if matched > 0 && count <= MOST_HISTORY + 1 {
                    break 'search;
                }
                return Middle::Pieces(vec![Piece::new(
                    bounds.original_start,
                    original_end - original_start,
                    bounds.modified_start,
                    modified_end - modified_start,
                )]);
            }

            reverse_start = clip(reverse_base - count, count, reverse_base, diagonals);
            reverse_end = clip(reverse_base + count, count, reverse_base, diagonals);
            let from_end = Advance {
                originals,
                modifieds,
                diagonals: (reverse_start, reverse_end),
                shift: reverse_base - reverse_offset,
                stop: (original_start, modified_start),
                other: &forward,
                meets: is_even.then_some((forward_base - count, forward_base + count)),
            };
            if let Some(met) = from_end.met(&mut reverse, false) {
                middle = met.at;
                if met.before >= met.other && count <= MOST_HISTORY + 1 {
                    break 'search;
                }
                return Middle::At(middle.0, middle.1);
            }

            if count <= MOST_HISTORY {
                forward_history.push(step(&forward, forward_start, forward_end, forward_base));
                reverse_history.push(step(&reverse, reverse_start, reverse_end, reverse_base));
            }
        }

        let from_start = Search {
            base: forward_base,
            start: forward_start,
            end: forward_end,
            offset: forward_offset,
            points: &forward,
            history: &forward_history,
        };
        let forward_pieces = walk_forward(&from_start, middle);
        let reverse_pieces = if *quit {
            let last = forward_pieces.last();
            let original = last.map_or(middle.0 + 1, |piece| {
                max(middle.0 + 1, piece.original_end())
            });
            let modified = last.map_or(middle.1 + 1, |piece| {
                max(middle.1 + 1, piece.modified_end())
            });
            vec![Piece::new(
                original,
                original_end - original + 1,
                modified,
                modified_end - modified + 1,
            )]
        } else {
            // With an odd difference the search ended before it took a step from the end.
            let kept = if is_even {
                reverse_history.len()
            } else {
                reverse_history.len().saturating_sub(1)
            };
            let history = reverse_history.get(..kept).unwrap_or_default();
            let from_end = Search {
                base: reverse_base,
                start: reverse_start,
                end: reverse_end,
                offset: reverse_offset,
                points: &reverse,
                history,
            };
            walk_reverse(&from_end, middle)
        };
        Middle::Pieces(concatenate(forward_pieces, reverse_pieces))
    }

    /// Moves differences to where they read well, and joins the ones that meet.
    fn prettify(&self, mut pieces: Vec<Piece>) -> Vec<Piece> {
        // As far down as they go.
        let mut index = 0;
        while index < pieces.len() {
            let mut piece = pieces[index];
            let next = pieces.get(index + 1).copied();
            let original_stop = next.map_or(self.original.len(), |next| next.original_start);
            let modified_stop = next.map_or(self.modified.len(), |next| next.modified_start);
            while piece.original_end() < original_stop
                && piece.modified_end() < modified_stop
                && (piece.original_length <= 0
                    || self
                        .original
                        .equal(piece.original_start, piece.original_end()))
                && (piece.modified_length <= 0
                    || self
                        .modified
                        .equal(piece.modified_start, piece.modified_end()))
            {
                // Down stops where it would trade lines that are equal to the space for lines that are not.
                if self.strictly_equal(piece.original_end(), piece.modified_end())
                    && !self.strictly_equal(piece.original_start, piece.modified_start)
                {
                    break;
                }
                piece.original_start += 1;
                piece.modified_start += 1;
            }
            pieces[index] = piece;
            if let Some(joined) = next.and_then(|next| overlap(&piece, &next)) {
                pieces[index] = joined;
                pieces.remove(index + 1);
                continue;
            }
            index += 1;
        }

        // Then up, to an empty line or the start of the text.
        let mut index = pieces.len();
        while index > 0 {
            index -= 1;
            // After a join this is the piece behind the joined one. There is always one, because the last piece never
            // joins on the way up: what it would slide over is the shared end of both texts, which was cut off before.
            let mut piece = pieces[index];
            let previous = index.checked_sub(1).map(|before| pieces[before]);
            let (original_stop, modified_stop) = previous.map_or((0, 0), |previous| {
                (previous.original_end(), previous.modified_end())
            });
            let mut best = 0;
            let mut best_score = self.boundary_score(&piece);
            for by in 1.. {
                let moved = Piece {
                    original_start: piece.original_start - by,
                    modified_start: piece.modified_start - by,
                    ..piece
                };
                if moved.original_start < original_stop
                    || moved.modified_start < modified_stop
                    || (piece.original_length > 0
                        && !self
                            .original
                            .equal(moved.original_start, moved.original_end()))
                    || (piece.modified_length > 0
                        && !self
                            .modified
                            .equal(moved.modified_start, moved.modified_end()))
                {
                    break;
                }
                let touches =
                    moved.original_start == original_stop && moved.modified_start == modified_stop;
                let score = 5 * i64::from(touches) + self.boundary_score(&moved);
                if score > best_score {
                    best_score = score;
                    best = by;
                }
            }
            piece.original_start -= best;
            piece.modified_start -= best;
            pieces[index] = piece;
            if let Some(joined) = previous.and_then(|previous| overlap(&previous, &piece)) {
                pieces[index - 1] = joined;
                pieces.remove(index);
                index += 1;
            }
        }

        if self.original.lines.is_some() && self.modified.lines.is_some() {
            self.improve_matches(&mut pieces);
        }
        pieces
    }

    /// Between two differences that are close, prefers to keep the longest lines in a row.
    fn improve_matches(&self, pieces: &mut [Piece]) {
        for index in 1..pieces.len() {
            let (one, other) = (pieces[index - 1], pieces[index]);
            let matched = other.original_start - one.original_end();
            let original_length = other.original_end() - one.original_start;
            let modified_length = other.modified_end() - one.modified_start;
            if matched >= 5 || original_length >= 20 || modified_length >= 20 {
                continue;
            }
            let Some((original, modified)) =
                self.better_match(&one, original_length, modified_length, matched)
            else {
                continue;
            };
            if original != one.original_end() || modified != one.modified_end() {
                pieces[index - 1].original_length = original - one.original_start;
                pieces[index - 1].modified_length = modified - one.modified_start;
                let (original_start, modified_start) = (original + matched, modified + matched);
                pieces[index] = Piece::new(
                    original_start,
                    other.original_end() - original_start,
                    modified_start,
                    other.modified_end() - modified_start,
                );
            }
        }
    }

    fn better_match(
        &self,
        from: &Piece,
        original_length: i64,
        modified_length: i64,
        length: i64,
    ) -> Option<(i64, i64)> {
        let mut best = None;
        let mut best_score = 0;
        for original in from.original_start..=from.original_start + original_length - length {
            for modified in from.modified_start..=from.modified_start + modified_length - length {
                let mut score = 0;
                for at in 0..length {
                    if !self.equal(original + at, modified + at) {
                        score = 0;
                        break;
                    }
                    score += self.original.trimmed(original + at).map_or(0, <[u16]>::len);
                }
                if score > best_score {
                    best_score = score;
                    best = Some((original, modified));
                }
            }
        }
        best
    }

    fn boundary_score(&self, piece: &Piece) -> i64 {
        i64::from(
            self.original
                .is_region_boundary(piece.original_start, piece.original_length),
        ) + i64::from(
            self.modified
                .is_region_boundary(piece.modified_start, piece.modified_length),
        )
    }
}

/// Collects elements that differ, one at a time and backwards.
struct Collector {
    pieces: Vec<Piece>,
    open: Piece,
}

impl Collector {
    const EMPTY: Piece = Piece::new(FAR, 0, FAR, 0);

    const fn new() -> Self {
        Self {
            pieces: Vec::new(),
            open: Self::EMPTY,
        }
    }

    fn close(&mut self) {
        if self.open.original_length > 0 || self.open.modified_length > 0 {
            self.pieces.push(self.open);
        }
        self.open = Self::EMPTY;
    }

    fn add(&mut self, original: i64, modified: i64, is_original: bool) {
        self.open.original_start = min(self.open.original_start, original);
        self.open.modified_start = min(self.open.modified_start, modified);
        if is_original {
            self.open.original_length += 1;
        } else {
            self.open.modified_length += 1;
        }
    }
}

/// Goes back over a search from the start.
fn walk_forward(search: &Search<'_>, middle: (i64, i64)) -> Vec<Piece> {
    let mut collector = Collector::new();
    let (mut points, mut base, mut lowest, mut highest) =
        (search.points, search.base, search.start, search.end);
    let mut relative = middle.0 - middle.1 - search.offset;
    let mut last = -FAR;
    // The points of the step itself, and then each step before it.
    for before in search.history.iter().rev().map(Some).chain([None]) {
        let diagonal = relative + base;
        let (below, above) = (point(points, diagonal - 1), point(points, diagonal + 1));
        if diagonal == lowest || (diagonal < highest && below < above) {
            let modified = above - relative - search.offset;
            if above < last {
                collector.close();
            }
            last = above;
            collector.add(above + 1, modified, false);
            relative = diagonal + 1 - base;
        } else {
            let original = below + 1;
            let modified = original - relative - search.offset;
            if original < last {
                collector.close();
            }
            last = original - 1;
            collector.add(original, modified + 1, true);
            relative = diagonal - 1 - base;
        }
        if let Some(step) = before {
            points = &step.points;
            base = step.base;
            lowest = 1;
            highest = step.points.len().cast_signed() as i64 - 1;
        }
    }
    collector.close();
    collector.pieces.reverse();
    collector.pieces
}

/// Goes back over a search from the end.
fn walk_reverse(search: &Search<'_>, middle: (i64, i64)) -> Vec<Piece> {
    let mut collector = Collector::new();
    let (mut points, mut base, mut lowest, mut highest) =
        (search.points, search.base, search.start, search.end);
    let mut relative = middle.0 - middle.1 - search.offset;
    let mut last = FAR;
    for before in search.history.iter().rev().map(Some).chain([None]) {
        let diagonal = relative + base;
        let (below, above) = (point(points, diagonal - 1), point(points, diagonal + 1));
        if diagonal == lowest || (diagonal < highest && below >= above) {
            let original = above - 1;
            let modified = original - relative - search.offset;
            if original > last {
                collector.close();
            }
            last = original + 1;
            collector.add(original + 1, modified + 1, true);
            relative = diagonal + 1 - base;
        } else {
            let modified = below - relative - search.offset;
            if below > last {
                collector.close();
            }
            last = below;
            collector.add(below + 1, modified + 1, false);
            relative = diagonal - 1 - base;
        }
        if let Some(step) = before {
            points = &step.points;
            base = step.base;
            lowest = 1;
            highest = step.points.len().cast_signed() as i64 - 1;
        }
    }
    collector.close();
    collector.pieces
}

fn concatenate(mut left: Vec<Piece>, mut right: Vec<Piece>) -> Vec<Piece> {
    if let (Some(last), Some(first)) = (left.last_mut(), right.first())
        && let Some(joined) = overlap(last, first)
    {
        *last = joined;
        right.remove(0);
    }
    left.append(&mut right);
    left
}

/// The two as one, when they meet. What is between them is equal, so it is as long in one text as in the other, and
/// they meet in both or in none.
fn overlap(left: &Piece, right: &Piece) -> Option<Piece> {
    (left.original_end() >= right.original_start).then(|| {
        Piece::new(
            left.original_start,
            right.original_end() - left.original_start,
            left.modified_start,
            right.modified_end() - left.modified_start,
        )
    })
}

/// Keeps a diagonal inside the table, on one that this step can reach.
const fn clip(diagonal: i64, count: i64, base: i64, diagonals: i64) -> i64 {
    if diagonal >= 0 && diagonal < diagonals {
        return diagonal;
    }
    let is_even = count % 2 == 0;
    if diagonal < 0 {
        return if is_even == (base % 2 == 0) { 0 } else { 1 };
    }
    if is_even == ((diagonals - base - 1) % 2 == 0) {
        diagonals - 1
    } else {
        diagonals - 2
    }
}

#[cfg(test)]
mod tests {
    use super::clip;

    #[test]
    fn a_diagonal_stays_in_the_table_as_in_monaco() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "clipped-diagonals") {
            let [diagonal, count, base, diagonals] =
                [0, 1, 2, 3].map(|index| case.argument::<i64>(index));
            case.assert_returns(&clip(diagonal, count, base, diagonals));
        }
    }
}
