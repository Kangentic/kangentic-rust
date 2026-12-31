//! Where JavaScript's text answers differently from Rust's, beside what `kangentic_shared_domain::js` has.

use std::borrow::Cow;

use serde_json::Value;

pub(crate) use kangentic_shared_domain::js::{
    Pattern, cut_to_string as first_units, in_property_order, is_space, join_spaces, length,
    stringify, trim, trim_end, trim_start,
};

/// `text.slice(-count)` for a count above 0, with half an emoji as U+FFFD.
pub(crate) fn last_units(text: &str, count: usize) -> Cow<'_, str> {
    let mut left = count;
    let mut start = text.len();
    for (index, character) in text.char_indices().rev() {
        if left < character.len_utf16() {
            return if left > 0 {
                Cow::Owned(format!("\u{fffd}{}", &text[start..]))
            } else {
                Cow::Borrowed(&text[start..])
            };
        }
        left -= character.len_utf16();
        start = index;
    }
    Cow::Borrowed(text)
}

/// `text.split(/\s+/)` without its empty parts.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|word| !word.is_empty())
}

/// `JSON.parse(text)`, or `None` where it throws.
///
/// A text cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads that back, and `serde_json`
/// refuses the whole document, so such a half is read as U+FFFD.
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&without_lone_halves(text)))
        .ok()
}

/// The text with each `\uXXXX` that is half a pair written as `\ufffd`.
fn without_lone_halves(text: &str) -> String {
    static ESCAPE: Pattern = Pattern::new(
        r"\\(?:u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2}|u([dD][89a-fA-F][0-9a-fA-F]{2})|[\s\S])",
    );
    ESCAPE.replace_all(text, |_, found| match found.group(1) {
        Some(_) => r"\ufffd".to_owned(),
        None => text[found.range()].to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_an_emoji_in_half_as_one_unit() {
        assert_eq!(first_units("a😀b", 2), "a\u{fffd}");
        assert_eq!(first_units("a😀b", 3), "a😀");
        assert_eq!(first_units("ab", 9), "ab");
        assert_eq!(last_units("a😀b", 2), "\u{fffd}b");
        assert_eq!(last_units("a😀b", 3), "😀b");
        assert_eq!(last_units("a😀b", 1), "b");
        assert_eq!(last_units("ab", 9), "ab");
    }

    #[test]
    fn reads_json_that_holds_half_an_emoji() {
        assert_eq!(
            parse_json(r#"["\ud83d", "\ud83d\ude00", "\\ud83d", "\ude00x", "\ud83d\u0041"]"#),
            Some(serde_json::json!([
                "\u{fffd}",
                "😀",
                "\\ud83d",
                "\u{fffd}x",
                "\u{fffd}A"
            ]))
        );
        assert_eq!(parse_json("{"), None);
    }
}
