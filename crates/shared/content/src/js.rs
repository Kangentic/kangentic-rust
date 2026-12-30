//! The places where JavaScript's text, numbers and regular expressions answer differently from Rust's.

use std::sync::OnceLock;

use kangentic_shared_types::Number;
use regress::{Match, Regex};
use serde_json::Value;

/// A character `\s` matches and `trim()` removes.
pub(crate) fn is_space(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

/// `text.trim()`.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.trimStart()`.
pub(crate) fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `text.trimEnd()`.
pub(crate) fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `text.replace(/\s+/g, ' ')`.
pub(crate) fn collapse_spaces(text: &str) -> String {
    collapse(text, is_space)
}

/// Each run of the characters `joins` picks, as one space.
pub(crate) fn collapse(text: &str, joins: impl Fn(char) -> bool) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut in_run = false;
    for character in text.chars() {
        let joined = joins(character);
        if !joined {
            collapsed.push(character);
        } else if !in_run {
            collapsed.push(' ');
        }
        in_run = joined;
    }
    collapsed
}

/// `text.replace(/\r\n?/g, '\n')`.
pub(crate) fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `text.length`.
pub(crate) fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `text.slice(0, count)`. Half an emoji at the cut becomes U+FFFD, because Rust text cannot hold it.
pub(crate) fn first_units(text: &str, count: usize) -> String {
    let mut left = count;
    let mut kept = String::new();
    for character in text.chars() {
        if left < character.len_utf16() {
            if left > 0 {
                kept.push('\u{fffd}');
            }
            break;
        }
        left -= character.len_utf16();
        kept.push(character);
    }
    kept
}

/// `Math.min(left, right)`, which is NaN when either is.
pub(crate) fn min(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.min(right)
    }
}

/// `Math.max(left, right)`, which is NaN when either is.
pub(crate) fn max(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.max(right)
    }
}

/// `Math.round(value)`: half goes up, toward positive infinity.
pub(crate) fn round(value: f64) -> f64 {
    let below = value.floor();
    if value - below >= 0.5 {
        below + 1.0
    } else {
        below
    }
}

/// `Math.hypot(x, y)`, rounded the way V8 does it.
pub(crate) fn hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    let largest = max(x, y);
    if largest == 0.0 {
        return 0.0;
    }
    let (x, y) = (x / largest, y / largest);
    (x * x + y * y).sqrt() * largest
}

/// `Math.exp(value)`. libm's `exp` is the one V8 has, but for this one value.
pub(crate) fn exp(value: f64) -> f64 {
    if value == 1.0 {
        std::f64::consts::E
    } else {
        libm::exp(value)
    }
}

/// `number.toString(36)`.
pub(crate) fn base_36(mut number: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.extend(char::from_digit((number % 36) as u32, 36));
        number /= 36;
        if number == 0 {
            return digits.iter().rev().collect();
        }
    }
}

/// `value.toFixed(2)`: a value exactly between two cents goes away from zero, where Rust picks the even one.
pub(crate) fn to_fixed_2(value: f64) -> String {
    if !value.is_finite() || value.abs() >= 1e21 {
        return Number::new(value).to_string();
    }
    // `(-0).toFixed(2)` has no sign.
    let value = if value == 0.0 { 0.0 } else { value };
    let eighths = value * 8.0;
    if eighths.fract() != 0.0 || eighths % 2.0 == 0.0 {
        return format!("{value:.2}");
    }
    // An odd number of eighths ends in 125, 375, 625 or 875, so the last digit kept never carries.
    let mut written = format!("{value:.3}");
    written.pop();
    let last = written.pop().and_then(|digit| digit.to_digit(10));
    written.push_str(&last.map_or(0, |digit| digit + 1).to_string());
    written
}

/// The text, unless it is missing or empty: what `if (text)` asks.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// `JSON.parse(text)`, or `None` where it throws.
///
/// Text the app cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads that back, and
/// `serde_json` refuses the whole document, so such a half is read as U+FFFD.
///
/// A number too large for a double is Infinity there, and refused here as well. It is read as `f64::MAX`,
/// because a [`Value`] cannot hold Infinity. One difference stays: lists and objects nested deeper than 128
/// levels are refused, which keeps a hostile file from using up the stack.
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&without_huge_numbers(&without_lone_halves(text))))
        .ok()
}

/// The text with each number that is too large for a double written as the largest one.
fn without_huge_numbers(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut fixed = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'"' => at = end_of_string(bytes, at),
            b'-' | b'0'..=b'9' => {
                let start = at;
                let is_part =
                    |byte: &u8| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E');
                while bytes.get(at).is_some_and(is_part) {
                    at += 1;
                }
                let written = &text[start..at];
                let is_huge = written.parse::<f64>().is_ok_and(f64::is_infinite);
                if is_huge && is_json_number(written) {
                    fixed.push_str(&text[copied..start]);
                    fixed.push_str(if *byte == b'-' { "-" } else { "" });
                    fixed.push_str("1.7976931348623157e308");
                    copied = at;
                }
            }
            _ => at += 1,
        }
    }
    fixed.push_str(&text[copied..]);
    fixed
}

/// Whether JSON allows a number to be written like this. By hand, as is every pattern the artifact viewer needs: its
/// page is read on each open, and a regular expression would bring 80 KB of engine along.
fn is_json_number(written: &str) -> bool {
    /// What follows the digits at the start, or `None` when there are none.
    fn past_digits(text: &str) -> Option<&str> {
        let rest = text.trim_start_matches(|digit: char| digit.is_ascii_digit());
        (rest.len() < text.len()).then_some(rest)
    }
    let whole = || {
        let number = written.strip_prefix('-').unwrap_or(written);
        let mut rest = match number.strip_prefix('0') {
            Some(rest) => rest,
            None => past_digits(number)?,
        };
        if let Some(fraction) = rest.strip_prefix('.') {
            rest = past_digits(fraction)?;
        }
        if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
            rest = past_digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent))?;
        }
        Some(rest.is_empty())
    };
    whole().unwrap_or(false)
}

/// The place after the JSON string that starts at `start`.
fn end_of_string(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'"' => return at + 1,
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    at
}

/// The text with each `\uXXXX` that is half a pair written as `\ufffd`.
fn without_lone_halves(text: &str) -> String {
    let unit_at = |at: usize| -> Option<u16> {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        let is_hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        is_hex.then(|| u16::from_str_radix(digits, 16).ok())?
    };
    let mut fixed = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(next) = text[at..].find('\\').map(|found| at + found) {
        fixed.push_str(&text[at..next]);
        let first = unit_at(next);
        let second = first.and_then(|_| unit_at(next + 6));
        let (copied, end) = match (first, second) {
            (Some(0xd800..=0xdbff), Some(0xdc00..=0xdfff)) => (&text[next..next + 12], next + 12),
            (Some(0xd800..=0xdfff), _) => ("\\ufffd", next + 6),
            (Some(_), _) => (&text[next..next + 6], next + 6),
            // Any other escape: the backslash and the character after it.
            (None, _) => {
                let escaped = text[next + 1..].chars().next();
                let end = next + 1 + escaped.map_or(0, char::len_utf8);
                (&text[next..end], end)
            }
        };
        fixed.push_str(copied);
        at = end;
    }
    fixed.push_str(&text[at..]);
    fixed
}

/// A regular expression of the original, as it was written there. It compiles on its first use.
#[derive(Debug)]
pub(crate) struct Pattern {
    source: &'static str,
    flags: &'static str,
    compiled: OnceLock<Regex>,
}

impl Pattern {
    /// `/source/`.
    pub(crate) const fn new(source: &'static str) -> Self {
        Self::with_flags(source, "")
    }

    /// `/source/flags`, without `g`: the call decides how many matches it wants.
    pub(crate) const fn with_flags(source: &'static str, flags: &'static str) -> Self {
        Self {
            source,
            flags,
            compiled: OnceLock::new(),
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "every pattern is a constant, and the tests use each one"
    )]
    pub(crate) fn regex(&self) -> &Regex {
        self.compiled.get_or_init(|| {
            Regex::with_flags(self.source, self.flags).expect("a pattern of the original")
        })
    }

    /// `pattern.test(text)`.
    pub(crate) fn matches(&self, text: &str) -> bool {
        self.regex().find(text).is_some()
    }

    /// `pattern.exec(text)?.[group]`.
    pub(crate) fn capture<'text>(&self, text: &'text str, group: usize) -> Option<&'text str> {
        let found = self.regex().find(text)?;
        found.group(group).map(|range| &text[range])
    }

    /// `text.replace(pattern, ...)`, for a pattern with the `g` flag.
    pub(crate) fn replace_all(
        &self,
        text: &str,
        written: impl Fn(&str, &Match) -> String,
    ) -> String {
        let mut replaced = String::with_capacity(text.len());
        let mut start = 0;
        for found in self.regex().find_iter(text) {
            replaced.push_str(&text[start..found.start()]);
            replaced.push_str(&written(text, &found));
            start = found.end();
        }
        replaced.push_str(&text[start..]);
        replaced
    }

    /// `text.split(pattern)`, for a pattern with no groups that never matches nothing.
    pub(crate) fn split<'text>(&self, text: &'text str) -> Vec<&'text str> {
        let mut parts = Vec::new();
        let mut start = 0;
        for found in self.regex().find_iter(text) {
            parts.push(&text[start..found.start()]);
            start = found.end();
        }
        parts.push(&text[start..]);
        parts
    }

    /// The expression as it was written.
    #[cfg(test)]
    pub(crate) fn source(&self) -> &'static str {
        self.source
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// `Math.min`, `Math.max` and `Math.hypot`: Rust's own pass over a NaN, JavaScript's do not.
    #[test]
    fn a_number_that_is_none_stays_none_and_an_endless_side_is_endless() {
        for (left, right) in [(f64::NAN, 1.0), (1.0, f64::NAN)] {
            assert!(min(left, right).is_nan());
            assert!(max(left, right).is_nan());
        }
        assert!(hypot(f64::NEG_INFINITY, f64::NAN).is_infinite());
        assert!(hypot(f64::NAN, f64::INFINITY).is_infinite());
    }

    #[test]
    fn cuts_by_utf16_units() {
        assert_eq!(first_units("a😀b", 1), "a");
        assert_eq!(first_units("a😀b", 2), "a\u{fffd}");
        assert_eq!(first_units("a😀b", 3), "a😀");
        assert_eq!(length("a😀b"), 4);
    }

    #[test]
    fn reads_json_that_holds_half_an_emoji() {
        assert_eq!(
            parse_json(r#"["\ud83d","\ud83d\ude00","\\ud83d","\ude00x"]"#),
            Some(serde_json::json!([
                "\u{fffd}",
                "😀",
                "\\ud83d",
                "\u{fffd}x"
            ]))
        );
        assert_eq!(parse_json(r#"["\"#), None);
        assert_eq!(parse_json("[1,]"), None);
    }

    #[test]
    fn reads_json_that_holds_a_huge_number() {
        let most = f64::MAX;
        assert_eq!(
            parse_json(r#"{"a":[1e999,-1E+999,1e-999,2.5],"b":"1e999 \" 1e999"}"#),
            Some(serde_json::json!({ "a": [most, -most, 0.0, 2.5], "b": "1e999 \" 1e999" }))
        );
        for refused in [
            "[01e999]", "[1.e999]", "[.5e999]", "[+1e999]", "[1e999", r#"["\"#,
        ] {
            assert_eq!(parse_json(refused), None, "{refused}");
        }
    }

    #[test]
    fn writes_a_number_in_base_36() {
        assert_eq!([0, 35, 36, 1_295].map(base_36), ["0", "z", "10", "zz"]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(5_000))]

        #[test]
        fn knows_a_number_as_the_pattern_does(written in "-?[0-9]{0,3}[.]?[0-9]{0,2}[eE]?[+-]?[0-9]{0,2}[-+.eE]?") {
            static JSON_NUMBER: Pattern =
                Pattern::new(r"^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$");
            prop_assert_eq!(is_json_number(&written), JSON_NUMBER.matches(&written));
        }

        #[test]
        fn leaves_whole_json_alone(text in ".*") {
            let written = serde_json::to_string(&text).unwrap();
            prop_assert_eq!(without_lone_halves(&written), written.clone());
            prop_assert_eq!(without_huge_numbers(&written), written);
        }

        #[test]
        fn never_panics_on_broken_json(text in r#"[\\"é😀1e9.-]*"#) {
            without_huge_numbers(&text);
        }

        #[test]
        fn never_panics_on_a_broken_escape(text in r#"[\\ud8cé😀"]*"#) {
            without_lone_halves(&text);
        }
    }
}
