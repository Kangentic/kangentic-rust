//! The few places JavaScript's numbers and text part ways with Rust's, where the difference shows.
//!
//! Chromium refuses `1920.0` for a whole-number parameter, and an agent reads the JSON the tools
//! answer with, so every number leaves here the way `JSON.stringify` writes it.

use std::time::Duration;

use jiff::Timestamp;
use serde::Serializer;
use serde_json::Value;

/// 2^53. Past it a JavaScript number no longer tells every whole number from the next.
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

/// The same for a number that can be missing.
pub(crate) fn serialize_option<S: Serializer>(
    value: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&value.map(number), serializer)
}

/// The same for a list of numbers.
pub(crate) fn serialize_all<S: Serializer>(
    values: &[f64],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(values.iter().copied().map(number))
}

/// `#[serde(serialize_with)]` for a moment, as `toISOString` writes it.
pub(crate) fn serialize_moment<S: Serializer>(
    moment: &Timestamp,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&iso_text(*moment))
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
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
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

/// `value.toFixed(2)` for a number that is not negative. A tie goes up, where Rust's own takes the even one.
pub(crate) fn two_decimals(value: f64) -> String {
    // Two decimals tie only on an odd number of eighths, and those are exact.
    let is_tie = (value * 8.0) % 2.0 == 1.0;
    let rounded = if is_tie {
        (value * 100.0).ceil() / 100.0
    } else {
        value
    };
    format!("{rounded:.2}")
}

/// `/\s/` and `trim()`: U+FEFF counts and U+0085 does not, the other way round from Rust.
pub(crate) fn is_whitespace(character: char) -> bool {
    character == '\u{FEFF}' || (character.is_whitespace() && character != '\u{85}')
}

/// `text.trim()`.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_whitespace)
}

/// How long a timer waits. One of less than a millisecond, of more than 24 days, or of no number at all
/// waits one millisecond. A part of a millisecond counts, and tokio waits it out whole as Node does.
pub(crate) fn timeout(milliseconds: f64) -> Duration {
    const LONGEST: f64 = 2_147_483_647.0;
    let waits = if (1.0..=LONGEST).contains(&milliseconds) {
        milliseconds
    } else {
        1.0
    };
    Duration::from_secs_f64(waits / 1000.0)
}

/// `date.toISOString()`.
pub(crate) fn iso_text(moment: Timestamp) -> String {
    format!("{moment:.3}")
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

    /// Node's documented rule for `setTimeout`.
    #[test]
    fn a_delay_out_of_range_is_one_millisecond() {
        for out_of_range in [0.0, -5.0, 0.9, f64::NAN, f64::INFINITY, 2_147_483_648.0] {
            assert_eq!(
                timeout(out_of_range),
                Duration::from_millis(1),
                "{out_of_range}"
            );
        }
        assert_eq!(
            timeout(2_147_483_647.0),
            Duration::from_millis(2_147_483_647)
        );
    }

    /// What Node's `toFixed(2)` gives for each.
    #[test]
    fn two_decimals_tie_upward() {
        let expected = [
            (0.125, "0.13"),
            (0.375, "0.38"),
            (0.625, "0.63"),
            (2.125, "2.13"),
            (0.4625, "0.46"),
            (1.005, "1.00"),
            (0.005, "0.01"),
            (0.0, "0.00"),
            (3.0, "3.00"),
        ];
        for (value, text) in expected {
            assert_eq!(two_decimals(value), text);
        }
    }

    /// What JavaScript's `String` and `Math.min` give.
    #[test]
    fn numbers_that_are_no_digits_read_as_javascript_writes_them() {
        let written = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.0].map(number_text);
        assert_eq!(written, ["NaN", "Infinity", "-Infinity", "0"]);
        assert!(min(f64::NAN, 1.0).is_nan() && min(1.0, f64::NAN).is_nan());
        assert_eq!(min(2.0, 1.0), 1.0);
    }

    /// Cut to the millisecond, never rounded up into the next one.
    #[test]
    fn a_moment_has_three_decimals() {
        let moment: Timestamp = "2026-01-01T00:00:00.0609999Z".parse().unwrap();
        assert_eq!(iso_text(moment), "2026-01-01T00:00:00.060Z");
        assert_eq!(iso_text(Timestamp::UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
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
