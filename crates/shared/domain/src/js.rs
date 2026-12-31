//! What JavaScript does and Rust does not, where an answer depends on it.

mod reg_exp;

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use jiff::civil::DateTime;
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ToSpan};
use kangentic_shared_types::Number;
use regex::Regex;
use serde_json::{Map, Value};

pub use reg_exp::Pattern;

/// JavaScript's `\s` as a character class for `regex`. It has U+FEFF and not U+0085, where Rust's has it
/// the other way round.
pub const SPACE: &str = r"[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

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
    let is_letter = |end: Option<&u8>| end.is_some_and(u8::is_ascii_graphic);
    // Most texts have nothing to take off.
    if is_letter(text.as_bytes().first()) && is_letter(text.as_bytes().last()) {
        return text;
    }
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

/// How many bytes [`units_in`] counts at once. A sum of this many fits in a byte: an emoji's first byte counts
/// for two, and three that count for none follow it.
const COUNTED_BYTES: usize = 254;

/// The UTF-16 units of the characters that start in `bytes`. A sum in bytes is what the compiler can do for many
/// at once.
fn units_in(bytes: &[u8]) -> usize {
    let units =
        |sum: u8, byte: &u8| sum + u8::from(!(0x80..0xC0).contains(byte)) + u8::from(*byte >= 0xF0);
    usize::from(bytes.iter().fold(0, units))
}

/// `text.length`
#[must_use]
pub fn length(text: &str) -> usize {
    text.as_bytes().chunks(COUNTED_BYTES).map(units_in).sum()
}

/// `text.slice(0, units)`, without the half an emoji a cut can leave at the end.
#[must_use]
pub fn first_units(text: &str, units: usize) -> &str {
    // No text has more units than bytes.
    if text.len() <= units {
        return text;
    }
    let mut taken = 0;
    let mut start = 0;
    for bytes in text.as_bytes().chunks(COUNTED_BYTES) {
        let with_these = taken + units_in(bytes);
        if with_these > units {
            break;
        }
        taken = with_these;
        start += bytes.len();
    }
    let start = text.ceil_char_boundary(start);
    let end = text[start..].char_indices().find(|(_, character)| {
        taken += character.len_utf16();
        taken > units
    });
    end.map_or(text, |(index, _)| &text[..start + index])
}

/// `text.slice(0, units)` as it is sent, written or shown, where half an emoji at the cut becomes U+FFFD. It is one unit
/// long too, so a length counted later stays the same.
#[must_use]
pub fn cut(text: &str, units: usize) -> Cow<'_, str> {
    let kept = first_units(text, units);
    if kept.len() < text.len() && length(kept) < units {
        return Cow::Owned(format!("{kept}\u{FFFD}"));
    }
    Cow::Borrowed(kept)
}

/// [`cut`] as a text of its own.
#[must_use]
pub fn cut_to_string(text: &str, units: usize) -> String {
    cut(text, units).into_owned()
}

/// `text.slice(text.length - units)`, without the half an emoji a cut can leave at the start.
#[must_use]
pub fn last_units(text: &str, units: usize) -> &str {
    if text.len() <= units {
        return text;
    }
    let mut taken = 0;
    let mut end = text.len();
    for bytes in text.as_bytes().rchunks(COUNTED_BYTES) {
        let with_these = taken + units_in(bytes);
        if with_these > units {
            break;
        }
        taken = with_these;
        end -= bytes.len();
    }
    // A character that starts before here was not counted yet.
    let end = text.ceil_char_boundary(end);
    let start = text[..end].char_indices().rev().find(|(_, character)| {
        taken += character.len_utf16();
        taken > units
    });
    start.map_or(text, |(index, character)| {
        &text[index + character.len_utf8()..]
    })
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
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `Boolean(value)`
#[must_use]
pub fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// [`is_truthy`] for a value that can be missing, which is `undefined`.
#[must_use]
pub fn is_truthy_if_any(value: Option<&Value>) -> bool {
    value.is_some_and(is_truthy)
}

/// `Number(text)`. `None` for `NaN`.
#[must_use]
pub fn to_number(text: &str) -> Option<f64> {
    let text = trim(text);
    if text.is_empty() {
        return Some(0.0);
    }
    for (prefixes, radix) in [(["0x", "0X"], 16), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes.iter().find_map(|prefix| text.strip_prefix(prefix)) {
            if digits.is_empty() {
                return None;
            }
            return digits.chars().try_fold(0.0, |number, digit| {
                Some(number * f64::from(radix) + f64::from(digit.to_digit(radix)?))
            });
        }
    }
    match text {
        "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        // Rust also reads "inf" and "nan", which JavaScript does not.
        _ if text.bytes().all(|byte| {
            byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-' | b'e' | b'E')
        }) =>
        {
            text.parse().ok()
        }
        _ => None,
    }
}

/// `Math.max(left, right)`, which is `NaN` when either is. Rust's `f64::max` takes the other one.
#[must_use]
pub const fn max(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.max(right)
    }
}

/// `Math.min(left, right)`, which is `NaN` when either is.
#[must_use]
pub const fn min(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.min(right)
    }
}

/// `Buffer.from(text, 'base64')`: takes both alphabets, passes over any other character, and ends at the first `=`.
/// It never fails.
#[must_use]
pub fn from_base64(text: &str) -> Vec<u8> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::RequireNone),
    );
    let mut characters: Vec<u8> = text
        .bytes()
        .take_while(|byte| *byte != b'=')
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'+' | b'/' => Some(byte),
            _ => byte.is_ascii_alphanumeric().then_some(byte),
        })
        .collect();
    if characters.len() % 4 == 1 {
        // Six bits, which make no byte.
        characters.pop();
    }
    // Only characters of the alphabet are left, in a length that decodes.
    LENIENT.decode(characters).unwrap_or_default()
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
    parse_utc_date(text).or_else(|| parse_any_date(text, zone))
}

/// [`parse_date`] for the one form `toISOString()` writes, which is what nearly every text is.
fn parse_utc_date(text: &str) -> Option<i64> {
    let bytes: &[u8; 24] = text.as_bytes().try_into().ok()?;
    let is_form = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'.'),
        (23, b'Z'),
    ];
    if is_form.iter().any(|(at, sign)| bytes[*at] != *sign) {
        return None;
    }
    let number = |from: usize, to: usize, lowest: i64, highest: i64| {
        let value = bytes[from..to].iter().try_fold(0, |value, digit| {
            digit
                .is_ascii_digit()
                .then(|| value * 10 + i64::from(digit - b'0'))
        });
        value.filter(|value| (lowest..=highest).contains(value))
    };
    let (year, month, day) = (
        number(0, 4, 0, 9999)?,
        number(5, 7, 1, 12)?,
        number(8, 10, 1, 31)?,
    );
    let (hour, minute, second) = (
        number(11, 13, 0, 23)?,
        number(14, 16, 0, 59)?,
        number(17, 19, 0, 59)?,
    );
    // Days since 1970-01-01, with the year starting in March so that a leap day comes last. 30 February is
    // 2 March, as JavaScript reads it.
    let months = month - 3;
    let year = year + months.div_euclid(12);
    let day_of_year = (153 * months.rem_euclid(12) + 2) / 5 + day - 1;
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let days = 365 * year + leap_days + day_of_year - 719_468;
    let seconds = ((days * 24 + hour) * 60 + minute) * 60 + second;
    Some(seconds * 1000 + number(20, 23, 0, 999)?)
}

fn parse_any_date(text: &str, zone: &TimeZone) -> Option<i64> {
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            r"^([0-9]{4})(?:-([0-9]{2})(?:-(0[1-9]|[12][0-9]|3[01]))?)?",
            r"(?:T([01][0-9]|2[0-4]):([0-5][0-9])(?::([0-5][0-9])(?:\.([0-9]+))?)?",
            r"(Z|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])?)?$",
        ))
    });
    let parts = ISO.captures(text)?;
    let part = |group: usize, missing: &'static str| {
        parts.get(group).map_or(missing, |part| part.as_str())
    };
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
    | AmbiguousOffset::Fold { before: offset, .. }) =
        zone.to_ambiguous_timestamp(wall_clock).offset();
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

/// [`stringify_pretty`] for an object's members.
#[must_use]
pub fn stringify_members_pretty(members: &Map<String, Value>) -> String {
    let mut written = String::new();
    write_members(members, Some(0), &mut written);
    written
}

/// `depth` is `None` for JSON on one line.
fn write_json(value: &Value, depth: Option<usize>, written: &mut String) {
    let inner = depth.map(|depth| depth + 1);
    match value {
        Value::Null => written.push_str("null"),
        Value::Bool(value) => written.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => {
            // Writing to a text cannot fail.
            let _ = match number
                .as_i64()
                .filter(|whole| whole.unsigned_abs() < 1 << 53)
            {
                Some(whole) => write!(written, "{whole}"),
                None => write!(
                    written,
                    "{}",
                    Number::new(number.as_f64().unwrap_or(f64::NAN))
                ),
            };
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
        Value::Object(members) => write_members(members, depth, written),
    }
}

fn write_members(members: &Map<String, Value>, depth: Option<usize>, written: &mut String) {
    let inner = depth.map(|depth| depth + 1);
    written.push('{');
    let mut write = |(index, (key, member)): (usize, (&String, &Value))| {
        start_member(index, inner, written);
        write_json_text(key, written);
        written.push_str(if inner.is_some() { ": " } else { ":" });
        write_json(member, inner, written);
    };
    if has_whole_number_key(members) {
        in_property_order(members)
            .into_iter()
            .enumerate()
            .for_each(&mut write);
    } else {
        members.iter().enumerate().for_each(&mut write);
    }
    end_members(members.is_empty(), depth, written);
    written.push('}');
}

fn write_json_text(text: &str, written: &mut String) {
    if !text
        .bytes()
        .any(|byte| byte < b' ' || matches!(byte, b'"' | b'\\'))
    {
        written.push('"');
        written.push_str(text);
        written.push('"');
        return;
    }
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

/// Whether JavaScript goes through the members in another order than they were added in.
fn has_whole_number_key(members: &Map<String, Value>) -> bool {
    members
        .keys()
        .any(|key| key.starts_with(|first: char| first.is_ascii_digit()))
}

/// Whether [`stringify`] writes the same for both.
fn is_written_the_same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| is_written_the_same(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            are_members_written_the_same(left, right, None)
        }
        _ => left == right,
    }
}

/// Whether [`stringify`] writes the same for both objects, as if neither had the key `without`.
#[must_use]
pub fn are_members_written_the_same(
    left: &Map<String, Value>,
    right: &Map<String, Value>,
    without: Option<&str>,
) -> bool {
    let is_asked = |member: &(&String, &Value)| Some(member.0.as_str()) != without;
    let is_same = |(left, right): ((&String, &Value), (&String, &Value))| {
        left.0 == right.0 && is_written_the_same(left.1, right.1)
    };
    let count = |members: &Map<String, Value>| members.iter().filter(is_asked).count();
    if count(left) != count(right) {
        return false;
    }
    if has_whole_number_key(left) || has_whole_number_key(right) {
        let ordered = |members| in_property_order(members).into_iter().filter(is_asked);
        return ordered(left).zip(ordered(right)).all(is_same);
    }
    let members = left
        .iter()
        .filter(is_asked)
        .zip(right.iter().filter(is_asked));
    members.into_iter().all(is_same)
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// Few keys and values, so that two of them are often the same.
    fn member() -> impl Strategy<Value = Vec<(String, Value)>> {
        let value = prop::sample::select(vec![
            serde_json::json!(1),
            serde_json::json!(1.0),
            serde_json::json!(-0.0),
            serde_json::json!(0),
            serde_json::json!("1"),
            serde_json::json!([null, true]),
            serde_json::json!({ "b": 1, "2": 1 }),
            serde_json::json!({ "2": 1.0, "b": 1 }),
        ]);
        prop::collection::vec(("[ab1]", value), 0..3)
    }

    proptest! {
        /// Days and hours that are not there are in it too.
        #[test]
        fn reads_a_date_by_hand_as_the_pattern_does(
            year in prop_oneof![0..=9999_u32, 1960..=2040_u32], month in 0..=13_u32, day in 0..=32_u32, hour in 0..=25_u32,
            minute in 0..=60_u32, second in 0..=60_u32, millisecond in 0..=999_u32,
        ) {
            let text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millisecond:03}Z");
            if let Some(read) = parse_utc_date(&text) {
                prop_assert_eq!(Some(read), parse_any_date(&text, &TimeZone::UTC), "{}", text);
            }
            prop_assert_eq!(parse_date(&text, &TimeZone::UTC), parse_any_date(&text, &TimeZone::UTC), "{}", text);
        }

        /// Long texts are counted in blocks, which a character can lie across.
        #[test]
        fn counts_units_as_one_character_after_the_other_does(
            pieces in prop::collection::vec(prop::sample::select(&["a", "é", "€", "🚀", "🚀🚀", "abcdefghijklmnopqrstuvwxyz"][..]), 0..200),
            units in 0..1200_usize,
        ) {
            let text = pieces.concat();
            let count = |text: &str| text.chars().map(char::len_utf16).sum::<usize>();
            prop_assert_eq!(length(&text), count(&text));
            let ends = || text.char_indices().map(|(index, _)| index).chain([text.len()]);
            let first = ends().rfind(|end| count(&text[..*end]) <= units).unwrap_or(0);
            prop_assert_eq!(first_units(&text, units), &text[..first]);
            let last = ends().find(|start| count(&text[*start..]) <= units).unwrap_or(0);
            prop_assert_eq!(last_units(&text, units), &text[last..]);
        }

        /// The longest blocks, with a character of four bytes across their end.
        #[test]
        fn counts_long_plain_texts_too(before in 240..270_usize, after in 0..600_usize, units in 0..900_usize) {
            let text = format!("{}🚀{}", "a".repeat(before), "a".repeat(after));
            let whole = before + 2 + after;
            prop_assert_eq!(length(&text), whole);
            // The emoji stays whole on either side.
            let first = if units == before + 1 { before } else { units.min(whole) };
            prop_assert_eq!(length(first_units(&text, units)), first);
            let last = if units == after + 1 { after } else { units.min(whole) };
            prop_assert_eq!(length(last_units(&text, units)), last);
        }

        #[test]
        fn two_values_are_written_the_same_when_their_texts_are(left in member(), right in member()) {
            let of = |members: &[(String, Value)]| Value::Object(members.iter().cloned().collect());
            let (first, second) = (of(&left), of(&right));
            prop_assert_eq!(is_written_the_same(&first, &second), stringify(&first) == stringify(&second));
            let without = |members: &[(String, Value)]| {
                stringify(&of(&members.iter().filter(|(key, _)| key != "a").cloned().collect::<Vec<_>>()))
            };
            let (Value::Object(first), Value::Object(second)) = (first, second) else { unreachable!() };
            prop_assert_eq!(are_members_written_the_same(&first, &second, Some("a")), without(&left) == without(&right));
        }
    }
}
