//! Reading JSON the way `JSON.parse` does.

use std::borrow::Cow;

use serde_json::Value;

/// `JSON.parse(bytes.toString('utf8'))`: bytes that are not UTF-8 become U+FFFD first.
///
/// JavaScript text can hold half an emoji, which `JSON.stringify` writes as `\ud83d` and `serde_json` refuses.
/// Rust text cannot hold it, so it is read as U+FFFD.
///
/// # Errors
/// When the text is not JSON.
pub fn parse(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let text = String::from_utf8_lossy(bytes);
    serde_json::from_str(&text).or_else(|error| match replace_half_characters(&text) {
        Cow::Borrowed(_) => Err(error),
        Cow::Owned(whole) => serde_json::from_str(&whole),
    })
}

/// The text with each `\uXXXX` that is half a character, and has no other half beside it, as `\ufffd`.
fn replace_half_characters(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let mut replaced = String::new();
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            at += 1;
            continue;
        }
        let Some(unit) = escaped_unit(bytes, at) else {
            // Another escape, `\\` among them: past both bytes, so its second one starts nothing.
            at += 2;
            continue;
        };
        let has_other_half =
            matches!(unit, 0xD800..=0xDBFF) && matches!(escaped_unit(bytes, at + 6), Some(0xDC00..=0xDFFF));
        if has_other_half {
            at += 12;
            continue;
        }
        if matches!(unit, 0xD800..=0xDFFF) {
            replaced.push_str(&text[copied..at]);
            replaced.push_str("\\ufffd");
            copied = at + 6;
        }
        at += 6;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    replaced.push_str(&text[copied..]);
    Cow::Owned(replaced)
}

/// The UTF-16 unit of the `\uXXXX` at `at`, or `None` when there is none.
fn escaped_unit(bytes: &[u8], at: usize) -> Option<u16> {
    let digits = bytes.get(at..at + 6)?.strip_prefix(b"\\u")?;
    if !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_half_a_character_as_the_replacement() {
        let cases = [
            (r#""\ud83d""#, "\u{FFFD}"),
            (r#""a\uDE00b""#, "a\u{FFFD}b"),
            (r#""\ud83d\ud83d\ude00""#, "\u{FFFD}\u{1F600}"),
            (r#""\ud83d\n""#, "\u{FFFD}\n"),
            (r#""\\ud83d\ud83d""#, "\\ud83d\u{FFFD}"),
            (r#""\ud83d\ude00""#, "\u{1F600}"),
        ];
        for (text, expected) in cases {
            assert_eq!(parse(text.as_bytes()).unwrap(), json!(expected), "{text}");
        }
    }

    #[test]
    fn still_refuses_what_is_not_json() {
        for text in ["", "{", r#""\ud83d"#, r#"{"a": SECRET}"#, "\u{FEFF}1"] {
            assert!(parse(text.as_bytes()).is_err(), "{text}");
        }
    }

    #[test]
    fn reads_bytes_that_are_not_utf8() {
        assert_eq!(parse(b"\"a\xFFb\"").unwrap(), json!("a\u{FFFD}b"));
    }
}
