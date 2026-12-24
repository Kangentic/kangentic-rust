//! What JavaScript does and Rust does not, where an answer here depends on it. Most of it is shared.

use kangentic_shared_types::Number;

pub(crate) use kangentic_shared_domain::js::{capitalize, is_space, length, round, trim};

/// `value.toFixed(1)`. From 10^21 up it is the number as JavaScript writes it, `Infinity` included.
pub(crate) fn to_fixed_1(value: f64) -> String {
    if value.abs() < 1e21 {
        kangentic_shared_domain::js::to_fixed(value, 1)
    } else {
        Number::new(value).to_string()
    }
}

/// `text.slice(start, end)` for places from 0 up. Half an emoji becomes U+FFFD.
pub(crate) fn slice(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text
        .encode_utf16()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect();
    String::from_utf16_lossy(&units)
}

/// `Math.max(left, right)`, which is `NaN` when either is. Rust's `f64::max` takes the other one.
pub(crate) fn max(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.max(right)
    }
}

/// `Math.min(left, right)`, which is `NaN` when either is.
pub(crate) fn min(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.min(right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_has_no_digits_to_round() {
        assert_eq!(to_fixed_1(f64::NAN), "NaN");
        assert_eq!(to_fixed_1(-1e21), "-1e+21");
    }

    #[test]
    fn passes_nan_on() {
        assert!(max(f64::NAN, 1.0).is_nan() && min(1.0, f64::NAN).is_nan());
    }
}
