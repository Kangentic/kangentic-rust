//! How JavaScript reads a value whose type nobody checked: the body of a request, a line of a log, a file.

use std::cmp::Ordering;

use kangentic_shared_domain::js;
pub(crate) use kangentic_shared_domain::js::is_truthy_if_any as is_truthy;
use kangentic_shared_domain::json_view::without_lone_halves;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// `JSON.parse(text)`. Text that was cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads
/// that back, and `serde_json` refuses the whole document, so such a half is read as U+FFFD.
pub(crate) fn parse_json<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_str(text).or_else(|error| match without_lone_halves(text) {
        Some(whole) => serde_json::from_str(&whole),
        None => Err(error),
    })
}

/// `String(value)`
pub(crate) fn in_words(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(_)) => "[object Object]".to_owned(),
        Some(Value::Array(items)) => {
            let word = |item: &Value| match item {
                Value::Null => String::new(),
                item => in_words(Some(item)),
            };
            items.iter().map(word).collect::<Vec<_>>().join(",")
        }
        Some(value) => js::stringify(value),
    }
}

/// `Number(text)`, and `NaN` for a text that is no number.
pub(crate) fn number_of(text: &str) -> f64 {
    let text = js::trim(text);
    let radix = match text.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => {
            // Rust also reads `inf` and `nan`, in any case.
            let digits = text.trim_start_matches(['+', '-']);
            let is_number =
                digits.starts_with(|first: char| first.is_ascii_digit() || first == '.');
            return match digits {
                "" if text.is_empty() => 0.0,
                "Infinity" => text.parse().unwrap_or(f64::NAN),
                _ if is_number => text.parse().unwrap_or(f64::NAN),
                _ => f64::NAN,
            };
        }
    };
    let digits = text[2..].chars().map(|digit| digit.to_digit(radix));
    let number = digits.fold(None, |number: Option<f64>, digit| {
        Some(number.unwrap_or(0.0) * f64::from(radix) + digit.map_or(f64::NAN, f64::from))
    });
    number.unwrap_or(f64::NAN)
}

/// `Number(value)`
pub(crate) fn number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(value) => f64::from(u8::from(*value)),
        Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
        value => number_of(&in_words(Some(value))),
    }
}

/// `value < text`
pub(crate) fn is_below(value: &Value, text: &str) -> bool {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => number(value) < number_of(text),
        value => js::compare_units(&in_words(Some(value)), text) == Ordering::Less,
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::Number;
    use serde_json::json;

    use super::*;

    #[test]
    fn puts_any_value_in_words() {
        let words = |value: Value| in_words(Some(&value));
        assert_eq!(in_words(None), "undefined");
        assert_eq!(words(json!(null)), "null");
        assert_eq!(words(json!(1.5)), "1.5");
        assert_eq!(words(json!({ "a": 1 })), "[object Object]");
        assert_eq!(words(json!(["a", null, [1, true]])), "a,,1,true");
    }

    #[test]
    fn reads_a_value_as_javascript_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "loose-value") {
            let value: Option<Value> = parse_json(&case.argument::<String>(0)).ok();
            let since: String = case.argument(1);
            // JSON has no NaN, so the recording holds each number as its text.
            case.assert_returns(&value.map(|value| {
                let number = Number::new(number(&value)).to_string();
                (
                    number,
                    is_truthy(Some(&value)),
                    is_below(&value, &since),
                    value,
                )
            }));
        }
    }
}
