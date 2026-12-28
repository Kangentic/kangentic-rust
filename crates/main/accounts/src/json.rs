//! `JSON.parse` for the files of a home, which another program may have written.

use std::borrow::Cow;

use serde::de::DeserializeOwned;

/// `JSON.parse`, or `None` where it throws.
///
/// Half of a surrogate pair, such as a text cut in the middle of an emoji, reads as U+FFFD, because Rust text cannot
/// hold it. Text nested more than 127 levels deep and a number too large for a double are refused, which the original
/// reads.
pub(crate) fn parse<Answer: DeserializeOwned>(text: &str) -> Option<Answer> {
    let parsed = serde_json::from_str(text);
    let parsed = parsed.or_else(|error| match without_lone_surrogates(text) {
        Cow::Borrowed(_) => Err(error),
        Cow::Owned(fixed) => serde_json::from_str(&fixed),
    });
    parsed.ok()
}

/// The text with every `\uD83D` that has no partner written as `\uFFFD`.
fn without_lone_surrogates(text: &str) -> Cow<'_, str> {
    let unit = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut fixed = Cow::Borrowed(text);
    let mut at = 0;
    while let Some(offset) = text.get(at..).and_then(|rest| rest.find('\\')) {
        at += offset;
        match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => at += 12,
            (Some(0xD800..=0xDFFF), _) => {
                // As long as what it replaces, so the places in both texts stay the same.
                fixed.to_mut().replace_range(at..at + 6, "\\uFFFD");
                at += 6;
            }
            // Past the backslash and what it escapes.
            _ => at += 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
        }
    }
    fixed
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn half_a_surrogate_pair_does_not_make_a_file_unreadable() {
        for (text, held) in [
            (r#""a\ud83db""#, Some("a\u{FFFD}b")),
            (r#""\ude00\ud83d\ude00""#, Some("\u{FFFD}\u{1F600}")),
            (r#""\\ud83d\ud83d""#, Some("\\ud83d\u{FFFD}")),
            (r#""\ud83d"#, None),
            ("\"\\", None),
            ("\"\\\u{e9}", None),
        ] {
            let parsed: Option<Value> = parse(text);
            assert_eq!(parsed.as_ref().and_then(Value::as_str), held, "{text}");
        }
    }
}
