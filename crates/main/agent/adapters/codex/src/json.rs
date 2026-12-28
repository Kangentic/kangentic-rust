//! `JSON.parse`, and the checks the original makes on what it gives.

use kangentic_agent_common::agent::cli_print::parse_json_line;
use serde_json::{Map, Value};

pub(crate) type Record = Map<String, Value>;

/// `JSON.parse(text)`, or `None` where it throws. Half an emoji in an object reads as U+FFFD.
pub(crate) fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| {
        let object = text.trim_matches([' ', '\t', '\r', '\n']);
        // `parse_json_line` would also skip what `JSON.parse` refuses around the object.
        (object.starts_with('{') && object.ends_with('}'))
            .then(|| parse_json_line(object))?
            .map(Value::Object)
    })
}

/// [`parse`], for a text that has to hold an object.
pub(crate) fn parse_record(text: &str) -> Option<Record> {
    match parse(text)? {
        Value::Object(record) => Some(record),
        _ => None,
    }
}

/// `value` as a condition of JavaScript.
pub(crate) fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_f64() != Some(0.0),
        Some(Value::String(value)) => !value.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `typeof record[key] === 'string' ? record[key] : undefined`
pub(crate) fn text<'record>(record: &'record Record, key: &str) -> Option<&'record str> {
    record.get(key)?.as_str()
}

/// [`text`], when it is not empty.
pub(crate) fn filled_text<'record>(record: &'record Record, key: &str) -> Option<&'record str> {
    text(record, key).filter(|text| !text.is_empty())
}

/// `isRecord(record[key]) ? record[key] : undefined`
pub(crate) fn object<'record>(record: &'record Record, key: &str) -> Option<&'record Record> {
    record.get(key)?.as_object()
}

/// `typeof record[key] === 'number' ? record[key] : undefined`
pub(crate) fn number(record: &Record, key: &str) -> Option<f64> {
    record.get(key)?.as_f64()
}

/// `Array.isArray(record[key]) ? record[key] : undefined`
pub(crate) fn list<'record>(record: &'record Record, key: &str) -> Option<&'record Vec<Value>> {
    record.get(key)?.as_array()
}
