//! The few places JavaScript's numbers and text part ways with Rust's, where the difference shows.
//!
//! Chromium refuses `1920.0` for a whole-number parameter, and an agent reads the JSON the tools
//! answer with, so every number leaves here the way `JSON.stringify` writes it.

use serde::Serializer;
use serde_json::Value;

/// Whole numbers past this no longer have a `i64` that is exact in both languages.
const LARGEST_EXACT_WHOLE: f64 = 9_007_199_254_740_992.0;

/// A number as `JSON.stringify` writes it: `1.0` is `1`, and `NaN` and the infinities are `null`.
pub(crate) fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= LARGEST_EXACT_WHOLE {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole, and inside the exact range"
        )]
        return Value::from(value as i64);
    }
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// `#[serde(serialize_with)]` for a number an agent or Chromium reads.
pub(crate) fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&number(*value), serializer)
}

/// `Math.max`, which answers `NaN` when either side is one. `f64::max` ignores it.
pub(crate) fn max(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.max(right)
    }
}

/// `Math.min`, with the same `NaN` rule.
pub(crate) fn min(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.min(right)
    }
}

/// `Math.round`: a tie goes up, so `-2.5` is `-2`.
pub(crate) fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// `String(value)` for a number.
pub(crate) fn number_text(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let magnitude = value.abs();
    if (1e-6..1e21).contains(&magnitude) {
        // The shortest digits that read back as this number, the same choice JavaScript makes.
        return value.to_string();
    }
    let scientific = format!("{value:e}");
    match scientific.split_once('e') {
        Some((digits, exponent)) if !exponent.starts_with('-') => format!("{digits}e+{exponent}"),
        _ => scientific,
    }
}

/// `/\s/` and `trim()`: U+FEFF counts and U+0085 does not, the other way round from Rust.
pub(crate) fn is_whitespace(character: char) -> bool {
    character == '\u{FEFF}' || (character.is_whitespace() && character != '\u{85}')
}

/// `text.trim()`.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_whitespace)
}

/// `text.length`.
pub(crate) fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `text.slice(0, limit)`. A cut through an emoji leaves U+FFFD, since Rust text cannot hold half.
pub(crate) fn clip(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_whole_number_has_no_decimal_point() {
        assert_eq!(number(1920.0).to_string(), "1920");
        assert_eq!(number(-0.0).to_string(), "0");
        assert_eq!(number(562.5).to_string(), "562.5");
        assert_eq!(number(f64::NAN), Value::Null);
        assert_eq!(number(f64::INFINITY), Value::Null);
    }

    #[test]
    fn clips_by_the_units_javascript_counts() {
        assert_eq!(clip("abc", 2), "ab");
        assert_eq!(clip("a\u{1F600}", 3), "a\u{1F600}");
        assert_eq!(clip("a\u{1F600}b", 2), "a\u{FFFD}");
    }

    proptest! {
        /// `Math.round(x)` is `Math.floor(x + 0.5)` wherever adding a half is exact.
        #[test]
        fn a_tie_rounds_up(halves in -1_000_000_i32..1_000_000) {
            let value = f64::from(halves) / 2.0;
            prop_assert_eq!(round(value), (value + 0.5).floor());
        }

        /// The text of a number reads back as that number.
        #[test]
        fn a_number_reads_back(value in proptest::num::f64::NORMAL) {
            prop_assert_eq!(number_text(value).parse::<f64>().ok(), Some(value));
        }
    }
}
