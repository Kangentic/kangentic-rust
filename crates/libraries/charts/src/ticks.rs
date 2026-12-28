//! Where the marks of an axis stand, and which of their labels show.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `getNiceTickValues.js`, `getTicks.js`. The
//! original counts with a decimal library, because the steps of 0.1 are not exact in an `f64`. Here a value is a
//! whole number of [`ONE`]ths, which holds every value of a chart.

/// Every axis asks for five marks.
const STEPS: i128 = 4;

const PLACES: usize = 20;
const ONE: i128 = 100_000_000_000_000_000_000;

/// The digits JavaScript writes for the value, as a whole number of [`ONE`]ths.
fn exact(value: f64) -> Option<i128> {
    let text = format!("{value}");
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let fraction = fraction.get(..PLACES).unwrap_or(fraction);
    format!("{whole}{fraction:0<PLACES$}").parse().ok()
}

fn number(value: i128) -> f64 {
    let sign = if value < 0 { "-" } else { "" };
    let value = value.unsigned_abs();
    let one = ONE.unsigned_abs();
    format!("{sign}{}.{:0>PLACES$}", value / one, value % one)
        .parse()
        .unwrap_or(0.0)
}

/// A step that is easy to read, so that [`STEPS`] of them cover the range: 1, 2, 15, 0.25.
fn step(range: i128, is_whole: bool) -> i128 {
    if range <= 0 {
        return 0;
    }
    // The power of ten that the first digit of the rough step stands for.
    let mut power = ONE;
    while power.saturating_mul(10 * STEPS) <= range {
        power *= 10;
    }
    while power > 1 && power * STEPS > range {
        power /= 10;
    }
    // A step from 1 to 10 is whole, and any other one goes by half of its first digit.
    let unit = if power == ONE {
        power
    } else {
        (power / 2).max(1)
    };
    let parts = unit * STEPS;
    let count = (range / parts) as f64 + (range % parts) as f64 / parts as f64;
    let step = count.ceil() as i128 * unit;
    if is_whole {
        (step + ONE - 1) / ONE * ONE
    } else {
        step
    }
}

/// The marks of an axis that starts at 0 and covers `highest`, which is never below 0: tokens and dollars.
#[must_use]
pub fn nice_ticks(highest: f64, is_whole: bool) -> Vec<f64> {
    let step = match exact(highest.max(0.0)) {
        Some(0) => ONE,
        Some(highest) => step(highest, is_whole),
        None => return Vec::new(),
    };
    (0..=STEPS)
        .map(|index| number(step.saturating_mul(index)))
        .collect()
}

/// The marks of an axis with a given range: steps from its lowest value, and its highest.
#[must_use]
pub fn fixed_ticks(lowest: f64, highest: f64) -> Vec<f64> {
    if lowest == highest {
        return vec![lowest];
    }
    let (Some(from), Some(to)) = (exact(lowest), exact(highest)) else {
        return vec![lowest, highest];
    };
    let step = step(to - from, false);
    let mut ticks: Vec<f64> = (0..)
        .map(|index| from + index * step)
        .take_while(|tick| *tick < to)
        .map(number)
        .collect();
    ticks.push(highest);
    ticks
}

/// Which labels give way when they do not all fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The last one shows, and the others from the end.
    End,
    /// The last one shows, then the others from the start.
    StartAndEnd,
}

/// A label that shows: which one, and where its middle stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub index: usize,
    pub at: f64,
}

/// The labels that fit from 0 to `length` with `gap` between them. `size_of` measures one, and is asked only
/// when it matters. The first or last one moves inwards when it would stick out.
#[must_use]
pub fn labels_that_fit(
    ticks: &[f64],
    length: f64,
    gap: f64,
    keep: Keep,
    mut size_of: impl FnMut(usize) -> f64,
) -> Vec<Shown> {
    let Some(last) = ticks.len().checked_sub(1) else {
        return Vec::new();
    };
    // Up the page the values fall, so everything is turned round.
    let sign = match ticks.get(1) {
        Some(second) if *second == ticks[0] => 0.0,
        Some(second) => (second - ticks[0]).signum(),
        None => 1.0,
    };
    let (mut start, mut end) = if sign == 1.0 {
        (0.0, length)
    } else {
        (length, 0.0)
    };
    let mut shown = Vec::new();
    // The later of two neighbors gives way, whichever end the walk comes from.
    let mut place = |index: usize, from_end: bool, start: &mut f64, end: &mut f64| {
        let mut at = ticks[index];
        let mut size = None;
        let mut half = |index| *size.get_or_insert_with(|| size_of(index)) / 2.0;
        if from_end && index == last {
            let over = sign * (at + sign * half(index) - *end);
            if over > 0.0 {
                at -= over * sign;
            }
        } else if !from_end && index == 0 {
            let under = sign * (at - sign * half(index) - *start);
            if under < 0.0 {
                at -= under * sign;
            }
        }
        if sign * at < sign * *start || sign * at > sign * *end {
            return;
        }
        let half = half(index);
        if sign * (at - sign * half - *start) < 0.0 || sign * (at + sign * half - *end) > 0.0 {
            return;
        }
        if from_end {
            *end = at - sign * (half + gap);
        } else {
            *start = at + sign * (half + gap);
        }
        shown.push(Shown { index, at });
    };
    match keep {
        Keep::End => {
            for index in (0..=last).rev() {
                place(index, true, &mut start, &mut end);
            }
        }
        Keep::StartAndEnd => {
            place(last, true, &mut start, &mut end);
            for index in 0..last {
                place(index, false, &mut start, &mut end);
            }
        }
    }
    shown.sort_by_key(|shown| shown.index);
    shown
}
