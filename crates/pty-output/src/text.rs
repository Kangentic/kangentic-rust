//! Text as JavaScript counts and trims it.

use regex::Regex;

/// `text.length`
pub fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// What `trim()` takes off, which is also what JavaScript's `\s` matches.
pub const fn is_space(character: char) -> bool {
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
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.trimEnd()`
pub fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// A pattern of the original, which is a constant.
pub fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}
