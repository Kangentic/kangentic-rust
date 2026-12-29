//! Where the marks of an axis stand, and which of their labels show.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `getNiceTickValues.js`, `getTicks.js`. The
//! original counts with a decimal library, because the steps of 0.1 are not exact in an `f64`. Here a value is a
//! whole number of parts of ten, and how small those are goes by the largest value.

/// Every axis asks for five marks.
const STEPS: i128 = 4;
/// How many digits the largest value is counted with. Four of its steps fit in an `i128`.
const DIGITS: i32 = 37;
/// The places a whole step is counted with: enough for a value of an axis of whole numbers.
const WHOLE_PLACES: i32 = 20;

/// The digits JavaScript writes for the value, and the power of ten they are to be taken by. 1.25 is 125 and -2.
/// None for what is not finite.
fn digits(value: f64) -> Option<(String, i32)> {
    let text = format!("{value:e}");
    let (digits, power) = text.split_once('e')?;
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let power = power.parse::<i32>().ok()? - fraction.len() as i32;
    Some((format!("{whole}{fraction}"), power))
}

/// The places after the point that a value this large is counted with.
fn places_of(largest: f64) -> Option<i32> {
    let (digits, power) = digits(largest)?;
    Some(DIGITS - digits.len() as i32 - power)
}

/// Ten to a power. None where it is not a whole number that fits.
fn ten_to(power: i32) -> Option<i128> {
    10_i128.checked_pow(u32::try_from(power).ok()?)
}

/// The value as a whole number of parts, of which 1 has ten to the power of `places`.
fn exact(value: f64, places: i32) -> Option<i128> {
    let (digits, power) = digits(value)?;
    let digits: i128 = digits.parse().ok()?;
    let shift = power + places;
    if digits == 0 || shift < 0 {
        // One with digits past the last place is so far below the largest value that it moves no mark.
        Some(0)
    } else {
        digits.checked_mul(ten_to(shift)?)
    }
}

fn number(value: i128, places: i32) -> f64 {
    format!("{value}e{}", -places).parse().unwrap_or_default()
}

/// A step that is easy to read, so that [`STEPS`] of them cover the range: 1, 2, 15, 0.25. `one` is how many parts
/// 1 has, if it is a whole number of them.
fn step(range: i128, one: Option<i128>) -> i128 {
    // The power of ten that the first digit of the rough step stands for.
    let mut power = 1;
    while power * 10 * STEPS <= range {
        power *= 10;
    }
    // A step from 1 to 10 is whole, and any other one goes by half of its first digit.
    let unit = if Some(power) == one {
        power
    } else {
        (power / 2).max(1)
    };
    let parts = unit * STEPS;
    let count = (range / parts) as f64 + (range % parts) as f64 / parts as f64;
    count.ceil() as i128 * unit
}

/// The marks of an axis that starts at 0 and covers `highest`, which is never below 0: tokens and dollars. There are
/// none for what is not finite.
#[must_use]
pub fn nice_ticks(highest: f64, is_whole: bool) -> Vec<f64> {
    let highest = highest.max(0.0);
    let ticks = |places: i32| {
        let one = ten_to(places);
        let step = match (step(exact(highest, places)?, one), one) {
            (0, Some(one)) => one,
            (step, Some(one)) if is_whole => (step + one - 1) / one * one,
            (step, _) => step,
        };
        let ticks = (0..=STEPS).map(|index| number(step * index, places));
        Some(ticks.collect())
    };
    let places = places_of(highest);
    let places = places.map(|places| {
        if is_whole {
            places.min(WHOLE_PLACES)
        } else {
            places
        }
    });
    places.and_then(ticks).unwrap_or_default()
}

/// The marks of an axis with a given range: steps from its lowest value, and its highest.
#[must_use]
pub fn fixed_ticks(lowest: f64, highest: f64) -> Vec<f64> {
    if lowest == highest {
        return vec![lowest];
    }
    let between = |places: i32| {
        let (from, to) = (exact(lowest, places)?, exact(highest, places)?);
        let step = step(to - from, ten_to(places));
        let ticks = (1..).map(move |index| from + index * step);
        let ticks = ticks.take_while(move |tick| *tick < to);
        Some(ticks.map(move |tick| number(tick, places)))
    };
    // An axis without an end has only its two ends.
    let places = places_of(lowest.abs().max(highest.abs()));
    let between = places.and_then(between).into_iter().flatten();
    std::iter::once(lowest)
        .chain(between)
        .chain([highest])
        .collect()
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
