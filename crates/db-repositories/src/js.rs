//! What JavaScript does and Rust does not, where a stored value depends on it.

use jiff::{SignedDuration, Timestamp};
use kangentic_shared_domain::js::{decode_uri_component, to_iso_string};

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

/// The time `milliseconds` before `time`, both as `toISOString()` writes them. A text that is no time stays as
/// it is, and no clock gives one.
pub(crate) fn earlier(time: &str, milliseconds: i64) -> String {
    time.parse::<Timestamp>()
        .ok()
        .and_then(|time| time.checked_sub(SignedDuration::from_millis(milliseconds)).ok())
        .map_or_else(|| time.to_owned(), to_iso_string)
}

/// `decodeURI(text)`, which leaves the escapes of the characters that divide an address. `None` when it throws.
pub(crate) fn decode_uri(text: &str) -> Option<String> {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        kept.push_str(&rest[..start]);
        rest = &rest[start..];
        let escape = rest.get(1..3)?;
        let is_divider = u8::from_str_radix(escape, 16).is_ok_and(|byte| b";/?:@&=+$,#".contains(&byte));
        // The `%` of an escape that stays is escaped itself, so that decoding gives it back.
        kept.push_str(if is_divider { "%25" } else { "%" });
        rest = &rest[1..];
    }
    kept.push_str(rest);
    decode_uri_component(&kept)
}

/// Whether `Date.parse(text)` gives a time, for the times this app writes.
pub(crate) fn is_time(text: &str) -> bool {
    text.parse::<Timestamp>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From `decodeURI` in Node.
    #[test]
    fn decodes_an_address() {
        assert_eq!(
            decode_uri("/a%20b%2Fc%c3%A9%23%25").as_deref(),
            Some("/a b%2Fc\u{e9}%23%")
        );
        for broken in ["/%", "/%4", "/%zz", "/%c3"] {
            assert_eq!(decode_uri(broken), None, "{broken}");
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
