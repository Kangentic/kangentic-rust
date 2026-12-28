//! Reads a service's answer the way the original does: it trusts the shape, so a missing field is an empty
//! text, and only reading into nothing fails.

use kangentic_shared_types::Number;
use serde_json::Value;

use crate::error::BoardError;

/// `JSON.parse(text)`
///
/// JavaScript also takes half of an emoji, as `"\ud83d"`. A text here cannot hold one, so it becomes
/// U+FFFD. `serde_json` refuses it, and with it everything else in the text.
pub(crate) fn parse_json(text: &str) -> Result<Value, BoardError> {
    serde_json::from_str(text).or_else(|error| {
        without_halves(text)
            .and_then(|text| serde_json::from_str(&text).ok())
            .ok_or_else(|| BoardError::unreadable_json(&error))
    })
}

/// The JSON with an escaped U+FFFD for each escaped half of a character. `None` when it has none.
fn without_halves(text: &str) -> Option<String> {
    let unit = |at: usize| u16::from_str_radix(text.get(at..at + 6)?.strip_prefix("\\u")?, 16).ok();
    let mut whole = String::with_capacity(text.len());
    let mut has_half = false;
    let mut rest = 0;
    while let Some(offset) = text[rest..].find('\\') {
        let at = rest + offset;
        whole.push_str(&text[rest..at]);
        let length = match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                has_half = true;
                whole.push_str("\\uFFFD");
                rest = at + 6;
                continue;
            }
            _ => 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
        };
        whole.push_str(&text[at..at + length]);
        rest = at + length;
    }
    whole.push_str(&text[rest..]);
    has_half.then_some(whole)
}

/// The text of a field.
pub(crate) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The text of a field that has one with something in it.
pub(crate) fn filled(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

/// The number of a field.
pub(crate) fn number(value: &Value) -> Option<Number> {
    value.as_f64().map(Number::new)
}

/// `value[key]`, which fails in JavaScript when `value` is nothing.
pub(crate) fn field<'answer>(value: &'answer Value, key: &str) -> Result<&'answer Value, BoardError> {
    if value.is_null() {
        return Err(read_into("null", key));
    }
    Ok(&value[key])
}

/// `value[key]`, where the value itself can be missing, and so can the field.
pub(crate) fn field_of<'answer>(
    value: Option<&'answer Value>,
    key: &str,
) -> Result<Option<&'answer Value>, BoardError> {
    match value {
        None => Err(read_into("undefined", key)),
        Some(Value::Null) => Err(read_into("null", key)),
        Some(value) => Ok(value.get(key)),
    }
}

/// V8's own text, which a connect dialog can show.
fn read_into(nothing: &str, key: &str) -> BoardError {
    BoardError::unexpected_shape(format!("Cannot read properties of {nothing} (reading '{key}')"))
}

/// `value[key]`, for a list the original goes through.
pub(crate) fn list<'answer>(value: &'answer Value, key: &str) -> Result<&'answer [Value], BoardError> {
    field(value, key)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| BoardError::unexpected_shape(format!("`{key}` is not a list")))
}
