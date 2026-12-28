//! Where JavaScript answers differently from Rust, beside what `kangentic_shared_domain::js` has.

use std::sync::LazyLock;

use jiff::tz::TimeZone;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_types::Number;
use serde_json::{Map, Value};

pub(crate) use kangentic_shared_domain::js::{
    in_property_order, is_space, last_units, stringify, stringify_pretty, trim, trim_end,
};

/// `JSON.parse(text)`, or `None` where it throws.
///
/// A text cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads that back and `serde_json`
/// refuses the whole document, so such a half is read as U+FFFD.
///
/// A number too large for a double is Infinity there, and refused here as well. It is read as `null`, which is how
/// JavaScript writes Infinity. One difference stays: more than 128 levels of lists and objects are refused.
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&without_huge_numbers(&without_lone_halves(text))))
        .ok()
}

fn without_huge_numbers(text: &str) -> String {
    // The closing quote is optional, so that a text cut inside a string is passed over once.
    static STRING_OR_NUMBER: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r#""(?:[^"\\]|\\[\s\S])*"?|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?"#,
            "",
        )
    });
    STRING_OR_NUMBER.replace_all_with(text, |found| {
        let found = found.get(0).map_or("", |found| found.as_str());
        let is_huge = !found.starts_with('"') && found.parse::<f64>().is_ok_and(f64::is_infinite);
        if is_huge { "null" } else { found }.to_owned()
    })
}

fn without_lone_halves(text: &str) -> String {
    static ESCAPE: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"\\(?:u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2}|u([dD][89a-fA-F][0-9a-fA-F]{2})|[\s\S])",
            "",
        )
    });
    ESCAPE.replace_all_with(text, |found| match (found.get(1), found.get(0)) {
        (None, Some(whole)) => whole.as_str().to_owned(),
        _ => r"\ufffd".to_owned(),
    })
}

/// A value with the members of every object in the order JavaScript keeps them.
pub(crate) fn in_order(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(in_order).collect(),
        Value::Object(members) => {
            let ordered = in_property_order(&members).into_iter();
            let ordered = ordered.map(|(key, member)| (key.clone(), in_order(member.clone())));
            Value::Object(ordered.collect())
        }
        value => value,
    }
}

/// `Object.entries(value)`: a list and a text have their positions as keys.
pub(crate) fn entries_of(value: &Value) -> Vec<(String, Value)> {
    let numbered = |items: Vec<Value>| {
        let keyed = items.into_iter().enumerate();
        keyed.map(|(index, item)| (index.to_string(), item)).collect()
    };
    match value {
        Value::Object(members) => {
            let ordered = in_property_order(members).into_iter();
            ordered
                .map(|(key, member)| (key.clone(), member.clone()))
                .collect()
        }
        Value::Array(items) => numbered(items.clone()),
        Value::String(text) => {
            let units = text.encode_utf16();
            numbered(
                units
                    .map(|unit| String::from_utf16_lossy(&[unit]).into())
                    .collect(),
            )
        }
        _ => Vec::new(),
    }
}

/// Whether JavaScript takes a value for true.
pub(crate) fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.is_empty(),
        Value::Number(number) => number.as_f64() != Some(0.0),
        _ => true,
    }
}

/// The members of a text that holds a JSON object. A list, a bare value and broken JSON have none.
pub(crate) fn parse_object(text: &str) -> Option<Map<String, Value>> {
    match parse_json(text)? {
        Value::Object(members) => Some(members),
        _ => None,
    }
}

/// `typeof value === 'number'` on read JSON, which holds no other number.
pub(crate) fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

/// A text that is not empty.
pub(crate) fn full_text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|text| !text.is_empty())
}

/// `Date.parse(text)`, or `None` for `NaN`.
pub(crate) fn parse_date(text: &str) -> Option<f64> {
    let milliseconds = kangentic_shared_domain::js::parse_date(text, &TimeZone::system())?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "JavaScript keeps a time in the same type"
    )]
    Some(milliseconds as f64)
}

/// A count of things, as JavaScript holds it.
pub(crate) fn count(things: usize) -> Number {
    #[expect(clippy::cast_precision_loss, reason = "JavaScript counts in the same type")]
    Number::new(things as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_json_that_holds_half_an_emoji() {
        assert_eq!(
            parse_json(r#"["\ud83d", "\ud83d\ude00", "\\ud83d", "\ude00x", "\ud83d\u0041"]"#),
            Some(json!([
                "\u{fffd}",
                "\u{1f600}",
                "\\ud83d",
                "\u{fffd}x",
                "\u{fffd}A"
            ]))
        );
        assert_eq!(parse_json("{"), None);
    }

    #[test]
    fn reads_json_that_holds_a_huge_number() {
        assert_eq!(
            parse_json(r#"{"a":1e999,"b":[-1e400, 2.5],"c":"1e999 \" 1e999","1e999":1}"#),
            Some(json!({ "a": null, "b": [null, 2.5], "c": "1e999 \" 1e999", "1e999": 1 }))
        );
        for broken in ["01e999", "+1e999", "1e999.5", r#"{"a":1e999,"b":"cut"#] {
            assert_eq!(parse_json(broken), None, "{broken}");
        }
    }
}
