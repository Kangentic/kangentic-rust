//! `JSON.parse`, and the checks the original makes on what it gives.

use kangentic_shared_domain::js::in_property_order;
use kangentic_shared_domain::json_view::{JsonView, without_lone_halves};
use kangentic_shared_types::Number;
use serde_json::{Map, Value};

pub(crate) type Record = Map<String, Value>;

/// `JSON.parse(text)`, or `None` where it throws.
///
/// A text cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads that back, and Rust's text cannot hold
/// it, so such a half reads as U+FFFD.
pub(crate) fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .ok()
        .or_else(|| serde_json::from_str(&without_lone_halves(text)?).ok())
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

/// `record[key] === true`
pub(crate) fn is_true(record: &Record, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

/// `typeof record[key] === 'number' && Number.isFinite(record[key]) ? record[key] : 0`
pub(crate) fn number_or_zero(record: &Record, key: &str) -> Number {
    record
        .get(key)
        .and_then(Value::as_f64)
        .map_or(Number::ZERO, Number::new)
}

/// The value as JavaScript holds it: the keys that look like an index first, and every number an `f64`.
pub(crate) fn as_javascript_holds_it(value: &JsonView<'_>) -> Value {
    match value {
        JsonView::List(items) => items.iter().map(as_javascript_holds_it).collect(),
        JsonView::Object(record) => {
            let members = record.members();
            let members: Record = members
                .map(|(key, member)| (key.to_owned(), as_javascript_holds_it(member)))
                .collect();
            if members
                .keys()
                .any(|key| key.starts_with(|first: char| first.is_ascii_digit()))
            {
                let ordered = in_property_order(&members).into_iter();
                Value::Object(
                    ordered
                        .map(|(key, member)| (key.clone(), member.clone()))
                        .collect(),
                )
            } else {
                Value::Object(members)
            }
        }
        JsonView::Number(number) => number
            .as_f64()
            .and_then(|number| serde_json::to_value(Number::new(number)).ok())
            .unwrap_or_else(|| value.to_value()),
        other => other.to_value(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_shared_domain::json_view::read_json;
    use serde_json::json;

    #[test]
    fn reads_half_an_emoji_wherever_it_is() {
        let halves = r#"["\ud83d", "\ud83d\ude00", "\\ud83d", "\ude00x", "\ud83d\u0041", {"\ud83d": 1}]"#;
        let read = json!(["\u{fffd}", "😀", "\\ud83d", "\u{fffd}x", "\u{fffd}A", { "\u{fffd}": 1 }]);
        assert_eq!(parse(halves), Some(read));
    }

    #[test]
    fn refuses_what_javascript_refuses() {
        // JavaScript takes only four characters for a space here, whatever `trim` does.
        for text in [
            "{",
            "",
            "{\"a\":\"\\ud83d\"}\u{a0}",
            "\u{feff}{\"a\":\"\\ud83d\"}",
            "[\"\\ud83d\"] x",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
        assert_eq!(
            parse(" {\"a\":\"\\ud83d\"}\r\n"),
            Some(json!({ "a": "\u{fffd}" }))
        );
    }

    /// The recordings hold these numbers too, but they are compared by value, and there 1.0 passes for 1.
    #[test]
    fn holds_a_number_as_javascript_does() {
        let held = json!({ "1": [2.5, 1e-7], "2": 12_345_678_901_234_567_000.0, "b": 1 });
        let text = r#"{"b":1.0,"2":12345678901234567890,"1":[2.50,1e-7]}"#;
        assert_eq!(read_json(text, as_javascript_holds_it), Some(held));
    }
}
