//! What JavaScript does and Rust does not, where an answer depends on it.

use std::cmp::Ordering;
use std::sync::LazyLock;

use jiff::civil::DateTime;
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ToSpan};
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

/// `text.trimStart()`
#[must_use]
pub fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `text.trimEnd()`
#[must_use]
pub fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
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

/// `text.slice(text.length - units)`, without the half an emoji a cut can leave at the start.
#[must_use]
pub fn last_units(text: &str, units: usize) -> &str {
    let mut taken = 0;
    let start = text.char_indices().rev().find(|(_, character)| {
        taken += character.len_utf16();
        taken > units
    });
    start.map_or(text, |(index, character)| &text[index + character.len_utf8()..])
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

/// `value.toFixed(digits)`, for a value below 10^21. A half goes away from zero, where Rust takes the even
/// digit.
#[must_use]
pub fn to_fixed(value: f64, digits: u8) -> String {
    // Makes -0 a 0, which JavaScript writes with no sign.
    let value = value + 0.0;
    let doubled_step = 2_f64.powi(i32::from(digits) + 1);
    let longer = format!("{value:.*}", usize::from(digits) + 1);
    // Only a value with this few binary digits can lie exactly between two results.
    let is_half = longer.ends_with('5') && (value * doubled_step).fract() == 0.0;
    let value = match is_half {
        true if value > 0.0 => value.next_up(),
        true => value.next_down(),
        false => value,
    };
    format!("{value:.*}", usize::from(digits))
}

/// `Number.parseInt(text, 10)`: the whole number the text starts with, after spaces. `None` for `NaN`.
#[must_use]
pub fn parse_int(text: &str) -> Option<f64> {
    let text = text.trim_start_matches(is_space);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1.0, digits),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(digits.len());
    let number: f64 = digits[..end].parse().ok()?;
    Some(sign * number)
}

/// `left < right` and `left > right` for two texts, which compare their UTF-16 units.
#[must_use]
pub fn compare_units(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

/// `encodeURIComponent(text)`
#[must_use]
pub fn encode_uri_component(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// `decodeURIComponent(text)`. `None` where it throws.
#[must_use]
pub fn decode_uri_component(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut parts = text.split('%');
    decoded.extend_from_slice(parts.next()?.as_bytes());
    for part in parts {
        let (digits, rest) = part.split_at_checked(2)?;
        // `from_str_radix` takes a sign.
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        decoded.push(u8::from_str_radix(digits, 16).ok()?);
        decoded.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(decoded).ok()
}

/// `Date.parse(text)` for the ISO 8601 texts JavaScript itself writes, and for the same with fewer digits, a
/// date alone or an offset, as milliseconds since 1970. `None` for `NaN`. A time with no offset is one in
/// `zone`, the computer's own, and a date alone is in UTC.
///
/// JavaScript also reads other forms, such as `Aug 1 2026`. Nothing the app reads is written that way, so they
/// are `None` here.
#[must_use]
pub fn parse_date(text: &str, zone: &TimeZone) -> Option<i64> {
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            r"^([0-9]{4})(?:-([0-9]{2})(?:-(0[1-9]|[12][0-9]|3[01]))?)?",
            r"(?:T([01][0-9]|2[0-4]):([0-5][0-9])(?::([0-5][0-9])(?:\.([0-9]+))?)?",
            r"(Z|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])?)?$",
        ))
    });
    let parts = ISO.captures(text)?;
    let part = |group: usize, missing: &'static str| parts.get(group).map_or(missing, |part| part.as_str());
    let (minute, second, fraction) = (part(5, "00"), part(6, "00"), part(7, "0"));
    // Counted from the start of the month, because JavaScript reads 30 February as 2 March.
    let mut days = part(3, "01").parse::<i64>().ok()? - 1;
    let mut hour = part(4, "00");
    if hour == "24" {
        if minute != "00" || second != "00" || fraction.bytes().any(|digit| digit != b'0') {
            return None;
        }
        hour = "00";
        days += 1;
    }
    // Milliseconds are the most JavaScript keeps.
    let fraction = &fraction[..fraction.len().min(3)];
    let (year, month, offset) = (&parts[1], part(2, "01"), part(8, "Z"));
    let start = format!("{year}-{month}-01T{hour}:{minute}:{second}.{fraction}");
    let time: Timestamp = format!("{start}{offset}").parse().ok()?;
    // Not a `Timestamp`, which ends a day before the year 9999 does.
    let time = time.as_millisecond() + days * 24 * 60 * 60 * 1000;
    let is_local = parts.get(4).is_some() && parts.get(8).is_none();
    if !is_local {
        return Some(time);
    }
    let start: DateTime = start.parse().ok()?;
    let wall_clock = start.checked_add(days.days()).unwrap_or(DateTime::MAX);
    Some(time - offset_at(wall_clock, zone))
}

/// How far `zone` is ahead of UTC, in milliseconds. For a time the clock skips or shows twice, JavaScript
/// takes the offset from before the change.
fn offset_at(wall_clock: DateTime, zone: &TimeZone) -> i64 {
    let (AmbiguousOffset::Unambiguous { offset }
    | AmbiguousOffset::Gap { before: offset, .. }
    | AmbiguousOffset::Fold { before: offset, .. }) = zone.to_ambiguous_timestamp(wall_clock).offset();
    i64::from(offset.seconds()) * 1000
}

/// `date.toISOString()`: `2026-08-04T12:00:00.000Z`
#[must_use]
pub fn to_iso_string(time: Timestamp) -> String {
    format!("{time:.3}")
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
