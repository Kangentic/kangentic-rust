//! What JavaScript does and Rust does not, where an answer here depends on it.

use kangentic_shared_types::Number;

/// Whether JavaScript's `\s` matches, which is also what `trim()` takes off.
pub(crate) const fn is_space(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | ' '
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

/// `text.trim()`
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.length`
pub(crate) fn length(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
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

/// `text.charAt(0).toUpperCase() + text.slice(1)`. A first letter that takes two UTF-16 units stays as it is,
/// because `charAt` gives half of it.
pub(crate) fn capitalize(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) if first.len_utf16() == 1 => first.to_uppercase().chain(characters).collect(),
        _ => text.to_owned(),
    }
}

/// `Math.round(value)`, where a half goes up: -2.5 is -2.
pub(crate) fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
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

/// `value.toFixed(1)`. A value exactly between two goes away from zero, where Rust takes the even one:
/// 1.25 is `1.3`.
pub(crate) fn to_fixed_1(value: f64) -> String {
    if !value.is_finite() || value.abs() >= 1e21 {
        return Number::new(value).to_string();
    }
    // Only a value that ends in .25 or .75 can be exactly between two. The next one out rounds the right way.
    let is_tie = (value * 4.0).fract() == 0.0 && (value * 2.0).fract() != 0.0;
    let value = match value {
        0.0 => 0.0, // -0 is written without its sign
        _ if !is_tie => value,
        _ if value > 0.0 => value.next_up(),
        _ => value.next_down(),
    };
    format!("{value:.1}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn writes_one_decimal_as_javascript_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "to-fixed-1") {
            case.assert_returns(&to_fixed_1(case.argument(0)));
        }
        assert_eq!(to_fixed_1(f64::NAN), "NaN");
    }

    #[test]
    fn passes_nan_on_and_rounds_a_half_up() {
        assert!(max(f64::NAN, 1.0).is_nan() && min(1.0, f64::NAN).is_nan());
        assert_eq!([round(-2.5), round(2.5), round(-0.4)], [-2.0, 3.0, 0.0]);
    }
}
