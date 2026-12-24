//! The few places where JavaScript's own functions answer differently from Rust's.

use jiff::Timestamp;
use kangentic_mobile_protocol::wire::json_value::javascript_number;
use serde_json::{Map, Value};

/// What `\s` and `trim()` take for white space, as the inside of a `regex` class.
pub(crate) const SPACE: &str =
    r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";

pub(crate) const fn is_space(character: char) -> bool {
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

pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.slice(0, units)`. A cut through an emoji leaves half of one, which reads as U+FFFD here.
pub(crate) fn first_units(text: &str, units: usize) -> String {
    let kept: Vec<u16> = text.encode_utf16().take(units).collect();
    String::from_utf16_lossy(&kept)
}

/// `Number.parseInt(text, 10) || 0`.
pub(crate) fn parse_int_or_zero(text: &str) -> f64 {
    let text = text.trim_start_matches(is_space);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<f64>().map_or(0.0, |whole| sign * whole)
}

/// Whether `if (value)` holds. A missing value is `undefined`.
pub(crate) fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

/// `new Date(milliseconds).toISOString()`. A time no date can hold, which the original throws on, gives
/// the last one that has a date.
pub(crate) fn iso_time(milliseconds: i64) -> String {
    Timestamp::from_millisecond(milliseconds)
        .unwrap_or(Timestamp::MAX)
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// `Date.parse(text)` for a time [`iso_time`] wrote. The app compares no other kind.
pub(crate) fn parse_iso_time(text: &str) -> Option<i64> {
    Some(text.parse::<Timestamp>().ok()?.as_millisecond())
}

/// `JSON.stringify(value, null, 2)`.
///
/// One difference is left. JavaScript moves a member whose name is a whole number to the front.
pub(crate) fn pretty_json(value: &Value) -> String {
    let mut written = String::new();
    write_pretty(value, 0, &mut written);
    written
}

fn write_pretty(value: &Value, depth: usize, written: &mut String) {
    match value {
        Value::Number(number) => written.push_str(&javascript_number(number.as_f64().unwrap_or(0.0))),
        Value::Array(items) if !items.is_empty() => {
            written.push('[');
            for (index, item) in items.iter().enumerate() {
                start_line(index, depth + 1, written);
                write_pretty(item, depth + 1, written);
            }
            end_line(depth, written);
            written.push(']');
        }
        Value::Object(members) if !members.is_empty() => {
            written.push('{');
            for (index, (name, member)) in members.iter().enumerate() {
                start_line(index, depth + 1, written);
                written.push_str(&Value::from(name.as_str()).to_string());
                written.push_str(": ");
                write_pretty(member, depth + 1, written);
            }
            end_line(depth, written);
            written.push('}');
        }
        other => written.push_str(&other.to_string()),
    }
}

fn start_line(index: usize, depth: usize, written: &mut String) {
    if index > 0 {
        written.push(',');
    }
    end_line(depth, written);
}

fn end_line(depth: usize, written: &mut String) {
    written.push('\n');
    written.push_str(&"  ".repeat(depth));
}

/// A member of a value that may not be an object.
pub(crate) fn text_member<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

/// An object from its members in order, without the ones that are `undefined`.
pub(crate) fn object<const COUNT: usize>(members: [(&str, Option<Value>); COUNT]) -> Value {
    let members = members.into_iter();
    Value::Object(
        members
            .filter_map(|(name, value)| Some((name.to_owned(), value?)))
            .collect::<Map<String, Value>>(),
    )
}
