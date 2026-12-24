//! `JSON.parse`, and the checks the originals make on what it gives.

use kangentic_agent_common::agent::cli_print::parse_json_line;
use kangentic_shared_domain::js::in_property_order;
use serde_json::{Map, Value};

pub(crate) type Record = Map<String, Value>;

/// `JSON.parse(text)`, or `None` where it throws. Half an emoji in an object reads as U+FFFD.
/// A number too large for a double is refused here, where the original reads it as infinity.
pub(crate) fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| {
        let start = text.trim_start_matches([' ', '\t', '\r', '\n']);
        // `parse_json_line` would also skip what `JSON.parse` refuses before the object.
        start
            .starts_with('{')
            .then(|| parse_json_line(start))?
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

/// `Array.isArray(record[key]) ? record[key] : undefined`
pub(crate) fn list<'record>(record: &'record Record, key: &str) -> Option<&'record Vec<Value>> {
    record.get(key)?.as_array()
}

/// Whether `value` passes as a condition of JavaScript.
pub(crate) fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_f64() != Some(0.0),
        Some(Value::String(value)) => !value.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// The value with its keys as JavaScript holds them: those that look like an index first.
pub(crate) fn as_javascript_holds_it(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(as_javascript_holds_it).collect(),
        Value::Object(members) => in_property_order(members)
            .into_iter()
            .map(|(key, member)| (key.clone(), as_javascript_holds_it(member)))
            .collect(),
        other => other.clone(),
    }
}

/// The members `{ ...value }` copies, in the order JavaScript holds them.
pub(crate) fn members_of(value: &Value) -> Vec<(String, Value)> {
    let numbered = |(index, item)| (usize::to_string(&index), item);
    match value {
        Value::Object(members) => in_property_order(members)
            .into_iter()
            .map(|(key, member)| (key.clone(), member.clone()))
            .collect(),
        Value::Array(items) => items.iter().cloned().enumerate().map(numbered).collect(),
        Value::String(text) => {
            let units: Vec<u16> = text.encode_utf16().collect();
            let unit = |unit: &u16| String::from_utf16_lossy(&[*unit]).into();
            units.iter().map(unit).enumerate().map(numbered).collect()
        }
        _ => Vec::new(),
    }
}
