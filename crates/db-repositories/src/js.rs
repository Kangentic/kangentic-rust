//! What JavaScript does and Rust does not, where a stored value depends on it.

use jiff::{SignedDuration, Timestamp};

/// `text.trim()`, which takes U+FEFF off and leaves U+0085, where Rust's does the opposite.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(|character: char| {
        character == '\u{FEFF}' || (character.is_whitespace() && character != '\u{85}')
    })
}

/// `text.length`
pub(crate) fn length(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `text.slice(text.length - units)`. Half an emoji becomes U+FFFD, as it does when the original's text is
/// written anywhere.
pub(crate) fn tail(text: &str, units: usize) -> String {
    let mut left = units;
    for (index, character) in text.char_indices().rev() {
        let size = character.len_utf16();
        if size > left {
            let half = if left > 0 { "\u{FFFD}" } else { "" };
            return format!("{half}{}", &text[index + character.len_utf8()..]);
        }
        left -= size;
    }
    text.to_owned()
}

/// `Math.round(value)`, where a half goes up.
pub(crate) fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// The time `milliseconds` before `time`, both as `toISOString()` writes them. A text that is no time stays as
/// it is, and no clock gives one.
pub(crate) fn earlier(time: &str, milliseconds: i64) -> String {
    time.parse::<Timestamp>()
        .ok()
        .and_then(|time| time.checked_sub(SignedDuration::from_millis(milliseconds)).ok())
        .map_or_else(|| time.to_owned(), iso)
}

/// Whether `Date.parse(text)` gives a time, for the times this app writes.
pub(crate) fn is_time(text: &str) -> bool {
    text.parse::<Timestamp>().is_ok()
}

/// `new Date(...).toISOString()`
pub(crate) fn iso(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_what_javascript_trims() {
        assert_eq!(trim("\u{FEFF}\t a \u{A0}\n"), "a");
        assert_eq!(trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
    }

    #[test]
    fn a_half_rounds_up() {
        for (value, rounded) in [(2.5, 3.0), (-2.5, -2.0), (0.499_999_999_999_999_94, 0.0)] {
            assert!((round(value) - rounded).abs() < f64::EPSILON, "{value}");
        }
    }

    #[test]
    fn an_earlier_time_keeps_its_form() {
        assert_eq!(
            earlier("2026-03-01T00:00:00.007Z", 86_400_007),
            "2026-02-28T00:00:00.000Z"
        );
    }
}
