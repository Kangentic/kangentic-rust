//! Reads a service's answer the way the original does: it trusts the shape, so a missing field is an empty
//! text, and only reading into nothing fails.

use crate::error::BoardError;
use crate::outside::Fetched;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::Number;
use serde_json::Value;

/// `JSON.parse(text)`, with half of an emoji read as every board reads it.
pub fn parse_json(text: &str) -> Result<Value, BoardError> {
    let text = Fetched {
        status: 200,
        headers: Vec::new(),
        body: Ok(text.as_bytes().to_vec()),
    };
    text.json()
}

/// The text of a field.
pub fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The text of a field that has one with something in it.
pub fn filled(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

/// The number of a field.
pub fn number(value: &Value) -> Option<Number> {
    value.as_f64().map(Number::new)
}

/// `String(value)` for an id.
pub fn id_text(id: &Value) -> String {
    match id {
        Value::String(id) => id.clone(),
        _ => number(id).map_or_else(|| "undefined".to_owned(), |id| id.to_string()),
    }
}

/// `String(value)`
pub fn shown(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(value) => value.to_string(),
        Value::Number(_) => id_text(value),
        Value::String(text) => text.clone(),
        Value::Array(values) => joined(values, ","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// `values.join(separator)`
pub fn joined(values: &[Value], separator: &str) -> String {
    let text = |value: &Value| {
        if value.is_null() {
            String::new()
        } else {
            shown(value)
        }
    };
    let texts: Vec<_> = values.iter().map(text).collect();
    texts.join(separator)
}

/// The texts of a list. `None` when it is no list.
pub fn strings(value: &Value) -> Option<Vec<String>> {
    let texts = value.as_array()?.iter().filter_map(Value::as_str);
    Some(texts.map(str::to_owned).collect())
}

/// `value[key]`, which fails in JavaScript when `value` is nothing.
pub fn field<'answer>(value: &'answer Value, key: &str) -> Result<&'answer Value, BoardError> {
    if value.is_null() {
        return Err(nothing("null", key));
    }
    Ok(&value[key])
}

/// `value[first][second]`
pub fn nested<'answer>(
    value: &'answer Value,
    first: &str,
    second: &str,
) -> Result<&'answer Value, BoardError> {
    field(value, first)?;
    match value.get(first) {
        Some(inner) => field(inner, second),
        None => Err(nothing("undefined", second)),
    }
}

/// V8's own text, which a connect dialog can show.
fn nothing(what: &str, key: &str) -> BoardError {
    BoardError::unexpected_shape(format!(
        "Cannot read properties of {what} (reading '{key}')"
    ))
}

/// `value ?? []`, for a list the original goes through.
pub fn rows(value: &Value) -> Result<&[Value], BoardError> {
    match value {
        Value::Null => Ok(&[]),
        Value::Array(rows) => Ok(rows),
        _ => Err(BoardError::unexpected_shape("the answer is not a list")),
    }
}

/// `value ?? []`, for a list inside an item.
pub fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The start of a refusal's body, or nothing when it cannot be read.
pub fn body_start(answer: &Fetched, units: usize) -> String {
    first_units(&answer.text().unwrap_or_default(), units).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A service that answers with something else must not read as a board with nothing on it.
    #[test]
    fn a_missing_list_is_empty_and_anything_else_is_refused() {
        assert!(rows(&Value::Null).unwrap().is_empty());
        assert_eq!(rows(&serde_json::json!([1])).unwrap().len(), 1);
        assert!(rows(&serde_json::json!({ "error": "no" })).is_err());
    }
}
