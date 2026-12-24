//! `JSON.parse`, and the checks the original makes on what it gives.

use kangentic_shared_domain::js::in_property_order;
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

/// The text with `\ufffd` for each `\uXXXX` that is half a pair. `None` when it has none.
fn without_lone_halves(text: &str) -> Option<String> {
    let unit_at = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut whole = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(found) = text.get(at..).and_then(|rest| rest.find('\\')) {
        at += found;
        at += match (unit_at(at), unit_at(at + 6)) {
            (Some(0xd800..=0xdbff), Some(0xdc00..=0xdfff)) => 12,
            (Some(0xd800..=0xdfff), _) => {
                whole.push_str(&text[copied..at]);
                whole.push_str("\\ufffd");
                copied = at + 6;
                6
            }
            // Any other escape. What follows the `\` can be a `\` too.
            _ => 2,
        };
    }
    (copied > 0).then(|| whole + &text[copied..])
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
pub(crate) fn as_javascript_holds_it(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(as_javascript_holds_it).collect(),
        Value::Object(members) => in_property_order(members)
            .into_iter()
            .map(|(key, member)| (key.clone(), as_javascript_holds_it(member)))
            .collect(),
        Value::Number(number) => number
            .as_f64()
            .and_then(|number| serde_json::to_value(Number::new(number)).ok())
            .unwrap_or_else(|| value.clone()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let read = parse(r#"{"b":1.0,"2":12345678901234567890,"1":[2.50,1e-7]}"#).unwrap();
        let held = json!({ "1": [2.5, 1e-7], "2": 12_345_678_901_234_567_000.0, "b": 1 });
        assert_eq!(as_javascript_holds_it(&read), held);
    }
}
