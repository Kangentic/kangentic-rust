//! Which lines and characters differ. Both of monaco's comparisons are here. `advanced` is its default, and the app
//! picks `legacy` for a large file.
//!
//! The original compares in a worker. Here it runs on the page's own thread, and rests at each [`Pace::breathe`].

mod advanced;
mod algorithms;
mod heuristics;
mod lcs;
mod legacy;

use crate::ranges::LinesDiff;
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
