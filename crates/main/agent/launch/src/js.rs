//! Where JavaScript's text answers differently from Rust's, beside what `kangentic_shared_domain::js` has.

use std::borrow::Cow;
use std::sync::OnceLock;

use regress::{Match, Regex};
use serde_json::Value;

pub(crate) use kangentic_shared_domain::js::{
    in_property_order, is_space, join_spaces, length, stringify, trim, trim_end, trim_start,
};

/// `text.slice(0, count)`. Half an emoji at the cut becomes U+FFFD, which is one unit long as well, so every
/// length counted later stays the original's.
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
    ESCAPE.replace_all(text, |found| match found.group(1) {
        Some(_) => r"\ufffd".to_owned(),
        None => text[found.range()].to_owned(),
    })
}

/// A regular expression of the original, as it was written there. It compiles on its first use.
#[derive(Debug)]
pub(crate) struct Pattern {
    source: &'static str,
    flags: &'static str,
    compiled: OnceLock<Regex>,
}

impl Pattern {
    /// `/source/`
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
    fn regex(&self) -> &Regex {
        self.compiled.get_or_init(|| {
            Regex::with_flags(self.source, self.flags).expect("a pattern of the original")
        })
    }

    /// `pattern.test(text)`
    pub(crate) fn matches(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    /// `pattern.exec(text)`
    pub(crate) fn find(&self, text: &str) -> Option<Match> {
        self.regex().find(text)
    }

    /// `text.matchAll(pattern)`
    pub(crate) fn find_all(&self, text: &str) -> impl Iterator<Item = Match> {
        self.regex().find_iter(text)
    }

    /// `text.replaceAll(pattern, ...)`
    pub(crate) fn replace_all(&self, text: &str, written: impl Fn(&Match) -> String) -> String {
        let mut replaced = String::with_capacity(text.len());
        let mut start = 0;
        for found in self.regex().find_iter(text) {
            replaced.push_str(&text[start..found.start()]);
            replaced.push_str(&written(&found));
            start = found.end();
        }
        replaced.push_str(&text[start..]);
        replaced
    }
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
