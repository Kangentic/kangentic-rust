//! What JavaScript does and Rust does not, where an answer depends on it.

use std::cmp::Ordering;
use std::sync::LazyLock;

use icu_collator::{Collator, CollatorBorrowed, options::CollatorOptions};
use kangentic_shared_types::Number;
use regex::Regex;
use serde_json::{Map, Value};

/// JavaScript's `\s` as a character class for `regex`. It has U+FEFF and not U+0085, where Rust's has it
/// the other way round.
pub const SPACE: &str =
    r"[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

/// Whether JavaScript's `\s` matches, which is also what `trim()` takes off.
#[must_use]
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
#[must_use]
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.length`
#[must_use]
pub fn length(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `text.slice(0, units)`, without the half an emoji a cut can leave at the end.
#[must_use]
pub fn first_units(text: &str, units: usize) -> &str {
    let mut taken = 0;
    let end = text.char_indices().find(|(_, character)| {
        taken += character.len_utf16();
        taken > units
    });
    end.map_or(text, |(index, _)| &text[..index])
}

/// `text.replace(/\s+/g, ' ')`
#[must_use]
pub fn join_spaces(text: &str) -> String {
    let mut joined = String::with_capacity(text.len());
    let mut in_space = false;
    for character in text.chars() {
        let space = is_space(character);
        if !space {
            joined.push(character);
        } else if !in_space {
            joined.push(' ');
        }
        in_space = space;
    }
    joined
}

/// `text.charAt(0).toUpperCase() + text.slice(1)`. A first letter that takes two UTF-16 units stays as it is,
/// because `charAt` gives half of it.
#[must_use]
pub fn capitalize(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) if first.len_utf16() == 1 => first.to_uppercase().chain(characters).collect(),
        _ => text.to_owned(),
    }
}

/// Whether the text is one or more of the digits 0 to 9: `/^\d+$/`.
#[must_use]
pub fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `Math.round(value)`, where a half goes up: -2.5 is -2.
#[must_use]
pub fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

static ENGLISH_ORDER: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the order of the root language is compiled in, and a test compares with it"
    )]
    Collator::try_new(Default::default(), CollatorOptions::default()).expect("the root order is compiled in")
});

/// `left.localeCompare(right)`, in English.
///
/// The original names no language, so it takes the one the app runs in, which is always `en-US`: the
/// packaged app ships no other.
#[must_use]
pub fn locale_compare(left: &str, right: &str) -> Ordering {
    ENGLISH_ORDER.compare(left, right)
}

/// `JSON.stringify(value)`: keys that look like whole numbers first, and numbers as JavaScript writes them.
#[must_use]
pub fn stringify(value: &Value) -> String {
    let mut written = String::new();
    write_json(value, None, &mut written);
    written
}

/// `JSON.stringify(value, null, 2)`
#[must_use]
pub fn stringify_pretty(value: &Value) -> String {
    let mut written = String::new();
    write_json(value, Some(0), &mut written);
    written
}

/// `depth` is `None` for JSON on one line.
fn write_json(value: &Value, depth: Option<usize>, written: &mut String) {
    let inner = depth.map(|depth| depth + 1);
    match value {
        Value::Null => written.push_str("null"),
        Value::Bool(value) => written.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => {
            written.push_str(&Number::new(number.as_f64().unwrap_or(f64::NAN)).to_string());
        }
        Value::String(text) => write_json_text(text, written),
        Value::Array(items) => {
            written.push('[');
            for (index, item) in items.iter().enumerate() {
                start_member(index, inner, written);
                write_json(item, inner, written);
            }
            end_members(items.is_empty(), depth, written);
            written.push(']');
        }
        Value::Object(members) => {
            written.push('{');
            for (index, (key, member)) in in_property_order(members).into_iter().enumerate() {
                start_member(index, inner, written);
                write_json_text(key, written);
                written.push_str(if inner.is_some() { ": " } else { ":" });
                write_json(member, inner, written);
            }
            end_members(members.is_empty(), depth, written);
            written.push('}');
        }
    }
}

fn write_json_text(text: &str, written: &mut String) {
    // A text always serializes, and `serde_json` escapes the same characters as JavaScript.
    written.push_str(&serde_json::to_string(text).unwrap_or_default());
}

fn start_member(index: usize, depth: Option<usize>, written: &mut String) {
    if index > 0 {
        written.push(',');
    }
    new_line(depth, written);
}

fn end_members(empty: bool, depth: Option<usize>, written: &mut String) {
    if !empty {
        new_line(depth, written);
    }
}

fn new_line(depth: Option<usize>, written: &mut String) {
    if let Some(depth) = depth {
        written.push('\n');
        written.extend(std::iter::repeat_n("  ", depth));
    }
}

/// The place of a key that JavaScript keeps before all others: a whole number below 2^32 - 1, written plainly.
fn array_index(key: &str) -> Option<u32> {
    let plain = is_digits(key) && (key == "0" || !key.starts_with('0'));
    if plain {
        key.parse().ok().filter(|index| *index != u32::MAX)
    } else {
        None
    }
}

/// An object's members in the order JavaScript goes through them: keys that are whole numbers first and in
/// order, then the others as they were added.
#[must_use]
pub fn in_property_order(members: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut ordered: Vec<(&String, &Value)> = members.iter().collect();
    // Stable, and `None` has to come last.
    ordered.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
    ordered
}

/// A pattern of the original, which is a constant.
pub(crate) fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}
