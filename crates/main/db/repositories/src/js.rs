//! What JavaScript does and Rust does not, where a stored value depends on it.

use jiff::{SignedDuration, Timestamp};
use kangentic_shared_domain::js::{decode_uri_component, to_iso_string};
use kangentic_shared_domain::json_view::without_lone_halves;
use serde::de::DeserializeOwned;

/// `JSON.parse(text)`. The original stores text that was cut in the middle of an emoji as `"\ud83d"` and reads it
/// back, and `serde_json` refuses the whole document. Such a half is read as U+FFFD, because Rust text cannot
/// hold it. A row that is then written again, as when one of its labels is renamed, keeps U+FFFD. The original
/// writes the half back.
pub(crate) fn parse_json<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_str(text).or_else(|error| match without_lone_halves(text) {
        Some(whole) => serde_json::from_str(&whole),
        None => Err(error),
    })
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

/// The time `milliseconds` before `time`, both as `toISOString()` writes them. A text that is no time stays as
/// it is, and no clock gives one.
pub(crate) fn earlier(time: &str, milliseconds: i64) -> String {
    time.parse::<Timestamp>()
        .ok()
        .and_then(|time| {
            time.checked_sub(SignedDuration::from_millis(milliseconds))
                .ok()
        })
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
        let is_divider =
            u8::from_str_radix(escape, 16).is_ok_and(|byte| b";/?:@&=+$,#".contains(&byte));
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
    use kangentic_port_fixtures::load;

    use super::*;

    #[test]
    fn decodes_an_address() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "decode-uri") {
            case.assert_returns(&decode_uri(&case.argument::<String>(0)));
        }
    }
}
