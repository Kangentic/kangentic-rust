//! The JavaScript text and number rules the originals rely on, past the ones `shared-domain` has.

use kangentic_shared_domain::js::SPACE;
pub use kangentic_shared_domain::js::{is_space, trim};
use regex::Regex;

/// The characters `.` does not match, and `^` and `$` stop at with the `m` flag.
#[must_use]
pub const fn is_line_break(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// A pattern as JavaScript reads it, written with S for `\s`, N for `\S` and D for `.`. Outside a class only.
///
/// Its other letters mean what they do in Rust, so write `[0-9]` for `\d`.
///
/// # Panics
///
/// When the pattern is not valid.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "every pattern is a constant, and the tests use each of them"
)]
pub fn pattern(source: &str) -> Regex {
    let mut written = String::with_capacity(source.len());
    for character in source.chars() {
        match character {
            'S' => written.push_str(SPACE),
            'N' => written.push_str(&SPACE.replacen('[', "[^", 1)),
            'D' => written.push_str(r"[^\n\r\u{2028}\u{2029}]"),
            _ => written.push(character),
        }
    }
    Regex::new(&written).expect("the pattern is valid")
}

/// `Number(text)`, or `None` for NaN.
#[must_use]
pub fn number(text: &str) -> Option<f64> {
    let text = trim(text);
    if text.is_empty() {
        return Some(0.0);
    }
    for (prefixes, radix) in [(["0x", "0X"], 16_u32), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes.iter().find_map(|prefix| text.strip_prefix(prefix)) {
            if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
                return None;
            }
            #[expect(
                clippy::cast_precision_loss,
                reason = "JavaScript rounds the whole number once too"
            )]
            let exact = u128::from_str_radix(digits, radix).map(|value| value as f64);
            // Past 128 bits each digit rounds, which can be one step off.
            let rounded = || {
                let digits = digits.chars().filter_map(|digit| digit.to_digit(radix));
                digits.fold(0.0_f64, |value, digit| {
                    value.mul_add(f64::from(radix), f64::from(digit))
                })
            };
            return Some(exact.unwrap_or_else(|_| rounded()));
        }
    }
    match text.strip_prefix(['+', '-']).unwrap_or(text) {
        "Infinity" if text.starts_with('-') => Some(f64::NEG_INFINITY),
        "Infinity" => Some(f64::INFINITY),
        // Rust also reads "inf" and "nan", which JavaScript does not.
        digits
            if digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || b"+-.eE".contains(&byte)) =>
        {
            text.parse().ok()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values Node 24 gives for `Number(text)`.
    #[test]
    fn reads_numbers_as_javascript_does() {
        for (text, expected) in [
            ("", Some(0.0)),
            (" 5\n", Some(5.0)),
            ("1.", Some(1.0)),
            (".5", Some(0.5)),
            ("+1e3", Some(1000.0)),
            ("0x1F", Some(31.0)),
            ("0x200000000000011", Some(144_115_188_075_855_904.0)),
            ("0b101", Some(5.0)),
            (
                "0x1000000000000000000000000000000000000000",
                Some(2.0_f64.powi(156)),
            ),
            (
                "0x1000000000000000000000000000000000000001",
                Some(2.0_f64.powi(156)),
            ),
            ("-Infinity", Some(f64::NEG_INFINITY)),
            ("Infinity", Some(f64::INFINITY)),
            ("+Infinity", Some(f64::INFINITY)),
            ("inf", None),
            ("nan", None),
            ("-0x1", None),
            ("0x", None),
            (".", None),
            ("5%", None),
            ("1_000", None),
        ] {
            assert_eq!(number(text), expected, "{text:?}");
        }
    }
}
