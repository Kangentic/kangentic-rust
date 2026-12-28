//! Which lines and characters differ. Both of monaco's comparisons are here. `advanced` is its default, and the app
//! picks `legacy` for a large file.
//!
//! The original compares in a worker. Here it runs on the page's own thread, and rests at each [`Pace::breathe`].

mod advanced;
mod algorithms;
mod heuristics;
mod lcs;
mod legacy;

use crate::ranges::{Change, InnerChange, LineRange, LinesDiff, Position, Range};
use crate::view::text::Text;
use std::cell::Cell;
use std::future::Future;

/// The clock, and when a long comparison lets the page draw.
pub trait Pace {
    /// Milliseconds, from any start.
    fn now(&self) -> f64;
    /// Called often. Comes back at once until the page has waited long enough.
    fn breathe(&self) -> impl Future<Output = ()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Advanced,
    Legacy,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompareOptions {
    pub algorithm: Algorithm,
    pub ignore_trim_whitespace: bool,
    /// Milliseconds. Zero is no limit.
    pub max_computation_time: f64,
}

/// Compares two texts, given as lines of UTF-16 units without their line ends.
pub async fn compare_lines<P: Pace>(
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    options: CompareOptions,
    pace: &P,
) -> LinesDiff {
    match options.algorithm {
        Algorithm::Advanced => advanced::compare(original, modified, options, pace).await,
        Algorithm::Legacy => legacy::compare(original, modified, options, pace).await,
    }
}

/// Compares two texts as the diff viewer does, which looks at no line when one of them is empty.
pub async fn compare_texts<P: Pace>(
    original: &Text,
    modified: &Text,
    options: CompareOptions,
    pace: &P,
) -> LinesDiff {
    let is_empty = |text: &Text| text.count() == 1 && text.line(1).is_empty();
    let whole = |text: &Text| Range::new(Position::new(1, 1), text.end());
    let diff = if !is_empty(original) {
        compare_lines(original.lines(), modified.lines(), options, pace).await
    } else if is_empty(modified) {
        LinesDiff::default()
    } else {
        let change = Change {
            original: LineRange::new(1, 2),
            modified: LineRange::new(1, modified.count() + 1),
            inner: Some(vec![InnerChange {
                original: whole(original),
                modified: whole(modified),
            }]),
        };
        LinesDiff {
            changes: vec![change],
            hit_timeout: false,
        }
    };
    LinesDiff {
        changes: normalized(diff.changes, original, modified),
        ..diff
    }
}

/// Lets changed text that fills whole lines on both sides end where the next line starts: `normalizeDocumentDiff`.
#[must_use]
pub fn normalized(mut changes: Vec<Change>, original: &Text, modified: &Text) -> Vec<Change> {
    let fills_lines = |text: &Text, range: &Range| {
        let Range { start, end } = range;
        start.column == 1 && end.column == text.last_column(end.line) && end.line < text.count()
    };
    for inner in changes
        .iter_mut()
        .filter_map(|change| change.inner.as_mut())
        .flatten()
    {
        let ends_at_start = inner.original.end.column == 1 && inner.modified.end.column == 1;
        if !ends_at_start
            && fills_lines(original, &inner.original)
            && fills_lines(modified, &inner.modified)
        {
            inner.original.end = Position::new(inner.original.end.line + 1, 1);
            inner.modified.end = Position::new(inner.modified.end.line + 1, 1);
        }
    }
    changes
}

/// How long a comparison may go on.
struct Deadline<'a, P> {
    pace: &'a P,
    start: f64,
    limit: f64,
    passed: Cell<bool>,
}

impl<'a, P: Pace> Deadline<'a, P> {
    fn new(pace: &'a P, limit: f64) -> Self {
        // Without a limit the original never asks the clock.
        let start = if limit == 0.0 { 0.0 } else { pace.now() };
        Self {
            pace,
            start,
            limit,
            passed: Cell::new(false),
        }
    }

    fn is_valid(&self) -> bool {
        if self.limit == 0.0 {
            return true;
        }
        if self.pace.now() - self.start >= self.limit {
            self.passed.set(true);
        }
        !self.passed.get()
    }
}

/// What JavaScript's `trim` and `\s` take for a space.
const fn is_js_space(unit: u16) -> bool {
    matches!(unit, 0x09..=0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF)
}

fn js_trim_start(text: &[u16]) -> &[u16] {
    let start = text
        .iter()
        .position(|unit| !is_js_space(*unit))
        .unwrap_or(text.len());
    text.get(start..).unwrap_or_default()
}

fn js_trim_end(text: &[u16]) -> &[u16] {
    let end = text
        .iter()
        .rposition(|unit| !is_js_space(*unit))
        .map_or(0, |last| last + 1);
    text.get(..end).unwrap_or_default()
}

fn js_trim(text: &[u16]) -> &[u16] {
    js_trim_end(js_trim_start(text))
}
