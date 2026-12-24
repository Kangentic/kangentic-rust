//! Reads a service's answer the way the original does: it trusts the shape, so a missing field is an empty
//! text, and only reading into nothing fails.

use kangentic_shared_types::Number;
use serde_json::Value;

use crate::error::BoardError;

/// `JSON.parse(text)`
pub(crate) fn parse_json(text: &str) -> Result<Value, BoardError> {
    serde_json::from_str(text).map_err(|error| BoardError::unreadable_json(&error))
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
        // V8's own text, which a connect dialog can show.
        let message = format!("Cannot read properties of null (reading '{key}')");
        return Err(BoardError::unexpected_shape(message));
    }
    Ok(&value[key])
}

/// `value[key]`, for a list the original goes through.
pub(crate) fn list<'answer>(value: &'answer Value, key: &str) -> Result<&'answer [Value], BoardError> {
    field(value, key)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| BoardError::unexpected_shape(format!("`{key}` is not a list")))
}
