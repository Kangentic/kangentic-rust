//! What the original's checks answer for JSON of any shape. People edit the board's files by hand, so any value
//! can be anywhere in them. `None` is a missing one, which is `undefined` there.

use kangentic_shared_domain::js::in_property_order;
pub(crate) use kangentic_shared_domain::js::is_truthy_if_any as is_truthy;
use kangentic_shared_types::Number;
use serde_json::Value;

use crate::config::Values;

/// `value === undefined || value === null`
pub(super) fn is_nothing(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::Null))
}

/// `isJsonObject`
pub(super) fn object(value: Option<&Value>) -> Option<&Values> {
    value?.as_object()
}

pub(super) fn text(value: Option<&Value>) -> Option<&str> {
    value?.as_str()
}

pub(super) fn list(value: Option<&Value>) -> Option<&Vec<Value>> {
    value?.as_array()
}

/// The entries that are objects, or none when it is no list (`readObjectList`).
pub(super) fn objects(value: Option<&Value>) -> impl Iterator<Item = &Values> {
    list(value)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

/// A value that is there and is no list (`isMalformedList`). A warning says so. A missing one is fine.
pub(super) fn is_malformed_list(value: Option<&Value>) -> bool {
    !is_nothing(value) && list(value).is_none()
}

/// `left === right`, for values that come from two places. So two lists or two objects are never the same.
pub(super) fn is_same(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) | (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::Bool(left)), Some(Value::Bool(right))) => left == right,
        (Some(Value::Number(left)), Some(Value::Number(right))) => left.as_f64() == right.as_f64(),
        (Some(Value::String(left)), Some(Value::String(right))) => left == right,
        _ => false,
    }
}

/// Whether two values hold the same, whatever the order of their keys (`jsonEqual`).
pub(super) fn json_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| json_equal(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left.iter().all(|(key, value)| {
                    right.get(key).is_some_and(|other| json_equal(value, other))
                })
        }
        _ => is_same(Some(left), Some(right)),
    }
}

/// `String(value)`
#[must_use]
pub fn string_of(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(on) => on.to_string(),
        Value::Number(number) => Number::new(number.as_f64().unwrap_or(f64::NAN)).to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let items = items.iter().map(|item| match item {
                Value::Null => String::new(),
                item => string_of(item),
            });
            items.collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// `Object.keys(value)`
pub(super) fn keys(members: &Values) -> impl Iterator<Item = &String> {
    in_property_order(members).into_iter().map(|(key, _)| key)
}

/// `{ ...base, ...over }`
pub(super) fn spread(base: &Values, over: &Values) -> Values {
    let mut both = base.clone();
    both.extend(over.clone());
    both
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn compares_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-json-equal") {
            case.assert_returns(&json_equal(&case.argument(0), &case.argument(1)));
        }
    }

    /// What a hand-written board file holds is shown in warnings as JavaScript writes it.
    #[test]
    fn a_value_reads_as_javascript_writes_it() {
        for (value, text) in [
            (serde_json::json!(null), "null"),
            (serde_json::json!(true), "true"),
            (serde_json::json!(1.0), "1"),
            (serde_json::json!(1.5), "1.5"),
            (serde_json::json!("a b"), "a b"),
            (serde_json::json!([1, null, [2, 3]]), "1,,2,3"),
            (serde_json::json!({ "a": 1 }), "[object Object]"),
        ] {
            assert_eq!(string_of(&value), text, "{value}");
        }
    }
}
