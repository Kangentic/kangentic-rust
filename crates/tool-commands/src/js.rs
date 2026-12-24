//! What JavaScript does and Rust does not, beside what `kangentic_shared_domain::js` has.

use kangentic_i18n::{Locale, format_number};
use kangentic_shared_domain::js::{first_units, in_property_order, length, round, trim};
use kangentic_shared_types::Number;
use serde_json::{Value, json};

/// `Number(text)`. `None` for `NaN`.
pub(crate) fn to_number(text: &str) -> Option<f64> {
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
        _ if text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-' | b'e' | b'E')) =>
        {
            text.parse().ok()
        }
        _ => None,
    }
}

/// `Number(value)`. `None` for `NaN`.
pub(crate) fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Null => Some(0.0),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        Value::Number(number) => number.as_f64(),
        value => to_number(&to_text(Some(value))),
    }
}

/// `Boolean(value)`
pub(crate) fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `String(value)`, where a missing value is `undefined`.
pub(crate) fn to_text(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(Value::Null) => "null".to_owned(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Number(number)) => Number::new(number.as_f64().unwrap_or(f64::NAN)).to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => {
            let texts = items.iter().map(|item| match item {
                Value::Null => String::new(),
                item => to_text(Some(item)),
            });
            texts.collect::<Vec<_>>().join(",")
        }
        Some(Value::Object(_)) => "[object Object]".to_owned(),
    }
}

/// A value that was read from JSON, as JavaScript writes it again: keys that are whole numbers come first, and
/// `1.0` is `1`.
pub(crate) fn rewritten(value: &Value) -> Value {
    match value {
        Value::Number(number) => json!(Number::new(number.as_f64().unwrap_or(f64::NAN))),
        Value::Array(items) => items.iter().map(rewritten).collect(),
        Value::Object(members) => {
            let members = in_property_order(members).into_iter();
            Value::Object(
                members
                    .map(|(key, member)| (key.clone(), rewritten(member)))
                    .collect(),
            )
        }
        value => value.clone(),
    }
}

/// `number.toLocaleString()`
pub(crate) fn grouped(value: f64) -> String {
    format_number(Locale::En, value)
}

/// `Math.round(value)`, as text.
pub(crate) fn rounded(value: f64) -> String {
    Number::new(round(value)).to_string()
}

/// A count as the JSON the original writes.
pub(crate) fn count(value: usize) -> Number {
    #[expect(clippy::cast_precision_loss, reason = "a count of rows is far below 2^53")]
    Number::new(value as f64)
}

/// `text.slice(0, units)`. A cut inside a character leaves U+FFFD, where JavaScript keeps its half.
pub(crate) fn cut(text: &str, units: usize) -> String {
    let mut kept = first_units(text, units).to_owned();
    if kept.len() < text.len() && length(&kept) < units {
        kept.push(char::REPLACEMENT_CHARACTER);
    }
    kept
}
