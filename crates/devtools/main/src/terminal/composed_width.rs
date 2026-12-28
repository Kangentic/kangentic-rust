//! The width an agent draws its rows at, read from its own output.
//!
//! A resize that never reached an agent leaves it drawing for the old width, while everything the app set
//! itself agrees. Runs of one character and erased spans that are as wide as a row give the width away.
//! Rows can arrive glued together, so a run may be up to six rows long.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::wcwidth_v11;
use kangentic_shared_types::Number;
use serde::Serialize;

/// How much of the end of the output is read, in UTF-16 units.
const TAIL_UNITS: usize = 48 * 1024;
/// A run narrower than this says nothing about the width.
const MIN_SIGNAL_COLUMNS: f64 = 40.0;
/// How many runs have to follow the last clear for the output before it to be left out.
const MIN_WINDOW_SAMPLES: usize = 3;
const MATCH_TOLERANCE_COLUMNS: f64 = 2.0;
/// How many rows one run can be.
const MAX_WRAP_MULTIPLE: u32 = 6;
/// How many different widths are compared. The ones seen first go.
const MAX_FOLD_CANDIDATES: usize = 1024;

/// A width that scores this near the best is as good as the best.
const NEAR_TIE_RATIO: f64 = 0.9;

const ESCAPE: u16 = 0x1b;
const ALT_SCREEN_ENTER: &str = "\u{1b}[?1049h";
const CLEAR_SCREEN: &str = "\u{1b}[2J";

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposedWidth {
    /// `None` when no run was wide enough.
    pub composed_cols: Option<Number>,
    /// How many runs that width explains.
    pub sample_count: u64,
    /// How much output was looked at, in UTF-16 units.
    pub window_chars: usize,
}

/// `measureComposedCols(rawScrollback, referenceCols)`. `reference_cols` is the terminal's own width, which
/// decides between widths that explain the output equally well.
#[must_use]
pub fn measure_composed_cols(raw_scrollback: &str, reference_cols: Option<f64>) -> ComposedWidth {
    let units: Vec<u16> = raw_scrollback.encode_utf16().collect();
    let mut tail = &units[units.len().saturating_sub(TAIL_UNITS)..];
    if let Some((0xdc00..=0xdfff, rest)) = tail.split_first() {
        tail = rest;
    }
    let window = after_last(tail, ALT_SCREEN_ENTER).unwrap_or(tail);
    let after_clear = after_last(window, CLEAR_SCREEN)
        .map(|after_clear| (after_clear, width_candidates(after_clear)))
        .filter(|(_, candidates)| candidates.len() >= MIN_WINDOW_SAMPLES);
    let (scanned, candidates) = after_clear.unwrap_or_else(|| (window, width_candidates(window)));

    let consistent: Vec<f64> = match reference_cols {
        Some(reference) => (candidates.iter().copied())
            .filter(|candidate| explains(reference, *candidate))
            .collect(),
        None => Vec::new(),
    };
    let evidence = if consistent.is_empty() {
        &candidates
    } else {
        &consistent
    };
    let best = base_width(evidence, reference_cols);
    ComposedWidth {
        composed_cols: best.map(|best| Number::new(best.width)),
        sample_count: best.map_or(0, |best| best.explained),
        window_chars: scanned.len(),
    }
}

/// `composedMatchesPty(composedCols, ptyCols)`: `None` when either width is not known.
#[must_use]
pub fn composed_matches_pty(composed_cols: Option<f64>, pty_cols: Option<f64>) -> Option<bool> {
    Some((composed_cols? - pty_cols?).abs() <= MATCH_TOLERANCE_COLUMNS)
}

/// What follows the last `marker`.
fn after_last<'units>(units: &'units [u16], marker: &str) -> Option<&'units [u16]> {
    let marker: Vec<u16> = marker.encode_utf16().collect();
    let at = (units.windows(marker.len())).rposition(|window| window == marker)?;
    Some(&units[at + marker.len()..])
}

/// The columns of every run of one character and every erased span that is wide enough to count.
fn width_candidates(window: &[u16]) -> Vec<f64> {
    let mut candidates = Vec::new();
    // The code point of the run, what it is drawn as, and how often it came.
    let mut run: Option<(u32, char, u32)> = None;
    let close = |run: &mut Option<(u32, char, u32)>, candidates: &mut Vec<f64>| {
        if let Some((_, character, length)) = run.take() {
            let columns = f64::from(length) * f64::from(wcwidth_v11(character));
            if columns >= MIN_SIGNAL_COLUMNS {
                candidates.push(columns);
            }
        }
    };
    let mut index = 0;
    while let Some(&unit) = window.get(index) {
        if unit == ESCAPE {
            close(&mut run, &mut candidates);
            index += escape_length(&window[index..], &mut candidates);
            continue;
        }
        if unit < 0x20 || unit == 0x7f {
            close(&mut run, &mut candidates);
            index += 1;
            continue;
        }
        // An escape can skip the first half of a pair. The half left behind is a character of its own.
        let (code_point, character) =
            match char::decode_utf16(window[index..].iter().copied()).next() {
                Some(Ok(character)) => (u32::from(character), character),
                _ => (u32::from(unit), char::REPLACEMENT_CHARACTER),
            };
        match &mut run {
            Some((last, _, length)) if *last == code_point => *length += 1,
            _ => {
                close(&mut run, &mut candidates);
                run = Some((code_point, character, 1));
            }
        }
        index += character.len_utf16();
    }
    close(&mut run, &mut candidates);
    candidates
}

/// How long the escape sequence at the start is. The columns it erases (`ECH`) are a candidate.
fn escape_length(data: &[u16], candidates: &mut Vec<f64>) -> usize {
    let is = |index: usize, wanted: char| data.get(index).copied() == u16::try_from(wanted).ok();
    if is(1, '[') {
        let Some(end) = (2..data.len()).find(|index| (0x40..=0x7e).contains(&data[*index])) else {
            return data.len();
        };
        if is(end, 'X') {
            let parameters = String::from_utf16_lossy(&data[2..end]);
            let count = js::parse_int(
                parameters
                    .strip_prefix(['?', '<', '>', '=', '!'])
                    .unwrap_or(&parameters),
            );
            candidates
                .extend(count.filter(|count| count.is_finite() && *count >= MIN_SIGNAL_COLUMNS));
        }
        return end + 1;
    }
    if is(1, ']') {
        for (end, unit) in data.iter().enumerate().skip(2) {
            if *unit == 0x07 {
                return end + 1;
            }
            if *unit == ESCAPE && is(end + 1, '\\') {
                return end + 2;
            }
        }
        return data.len();
    }
    if is(1, '(') || is(1, ')') || is(1, '#') {
        return 3;
    }
    2
}

/// How many rows of `base_width` a run of `candidate` columns is.
fn wrap_multiple(base_width: f64, candidate: f64) -> f64 {
    js::round(candidate / base_width)
}

fn explains(base_width: f64, candidate: f64) -> bool {
    let multiple = wrap_multiple(base_width, candidate);
    (1.0..=f64::from(MAX_WRAP_MULTIPLE)).contains(&multiple)
        && (candidate - multiple * base_width).abs() <= MATCH_TOLERANCE_COLUMNS
}

#[derive(Debug, Clone, Copy)]
struct BaseWidth {
    width: f64,
    explained: u64,
    score: f64,
}

/// The width that explains the most of the candidates, where a long run counts for more than a short one.
/// `None` when there are none.
fn base_width(candidates: &[f64], reference_cols: Option<f64>) -> Option<BaseWidth> {
    let first = *candidates.first()?;
    // Whole numbers of 40 and up, so their bits tell them apart.
    let mut counts: IndexMap<u64, u32> = IndexMap::new();
    for candidate in candidates {
        *counts.entry(candidate.to_bits()).or_default() += 1;
    }
    counts.drain(..counts.len().saturating_sub(MAX_FOLD_CANDIDATES));

    let widths: IndexSet<u64> = (counts.keys())
        .flat_map(|candidate| {
            (1..=MAX_WRAP_MULTIPLE)
                .map(|multiple| js::round(f64::from_bits(*candidate) / f64::from(multiple)))
                .filter(|width| *width >= MIN_SIGNAL_COLUMNS)
                .map(f64::to_bits)
        })
        .collect();
    let scored: Vec<BaseWidth> = (widths.into_iter())
        .map(|width| score(f64::from_bits(width), &counts))
        .filter(|scored| scored.explained > 0)
        .collect();
    let Some(best_score) = scored.iter().map(|scored| scored.score).reduce(f64::max) else {
        return Some(BaseWidth {
            width: first,
            explained: 1,
            score: 0.0,
        });
    };
    let is_better = |next: &BaseWidth, best: &BaseWidth| match reference_cols {
        Some(reference) => {
            let next_distance = (next.width - reference).abs();
            let best_distance = (best.width - reference).abs();
            next_distance < best_distance
                || (next_distance == best_distance && next.width > best.width)
        }
        None => next.width > best.width,
    };
    (scored.into_iter())
        .filter(|scored| scored.score >= best_score * NEAR_TIE_RATIO)
        .reduce(|best, next| if is_better(&next, &best) { next } else { best })
}

fn score(width: f64, counts: &IndexMap<u64, u32>) -> BaseWidth {
    let mut scored = BaseWidth {
        width,
        explained: 0,
        score: 0.0,
    };
    for (candidate, count) in counts {
        let candidate = f64::from_bits(*candidate);
        if !explains(width, candidate) {
            continue;
        }
        scored.explained += u64::from(*count);
        let distance = (candidate - wrap_multiple(width, candidate) * width).abs();
        scored.score += (f64::from(*count) * candidate.sqrt()) / (1.0 + distance);
    }
    scored
}
