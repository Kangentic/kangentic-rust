//! What JavaScript does and Rust does not, beside what `kangentic_shared_domain::js` has.

use kangentic_i18n::{Locale, format_number};
pub(crate) use kangentic_shared_domain::js::{cut_to_string as cut, is_truthy, to_number};
use kangentic_shared_domain::js::{first_units, in_property_order, length, round, stringify};
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};

/// `Number(value)`. `None` for `NaN`.
pub(crate) fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Null => Some(0.0),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        Value::Number(number) => number.as_f64(),
        value => to_number(&to_text(Some(value))),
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
    #[expect(
        clippy::cast_precision_loss,
        reason = "a count of rows is far below 2^53"
    )]
    Number::new(value as f64)
}

/// `JSON.stringify(text.slice(0, units) + end)`, where `end` is plain text. Half a character is written as its
/// escape, `\ud83d`, as the original does.
pub(crate) fn quoted_cut(text: &str, units: usize, end: &str) -> String {
    let kept = first_units(text, units);
    let split = text.get(kept.len()..).unwrap_or_default().chars().next();
    let half = split
        .filter(|_| length(kept) < units)
        .map_or_else(String::new, |split| {
            format!("\\u{:04x}", split.encode_utf16(&mut [0; 2])[0])
        });
    let quoted = stringify(&json!(kept));
    let open = quoted.strip_suffix('"').unwrap_or(&quoted);
    format!("{open}{half}{end}\"")
}

/// `Object.entries(value)`: a list has its places as keys, a text the places of its characters, and any other value
/// that is no object has nothing.
pub(crate) fn entries(value: &Value) -> Map<String, Value> {
    match value {
        Value::Object(_) => match rewritten(value) {
            Value::Object(members) => members,
            _ => Map::new(),
        },
        Value::Array(items) => {
            let items = items.iter().enumerate();
            items
                .map(|(place, item)| (place.to_string(), rewritten(item)))
                .collect()
        }
        Value::String(text) => {
            let units = text.encode_utf16().enumerate();
            units
                .map(|(place, unit)| (place.to_string(), json!(String::from_utf16_lossy(&[unit]))))
                .collect()
        }
        _ => Map::new(),
    }
}

/// The text, unless it is missing or empty. JavaScript takes an empty one for none.
pub(crate) fn filled(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}
