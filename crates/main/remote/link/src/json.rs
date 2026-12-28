//! Reading JSON the way `JSON.parse` does, and a JSON value as JavaScript's text.

use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::stringify;
use serde_json::Value;

/// `JSON.parse(bytes.toString('utf8'))`: bytes that are not UTF-8 become U+FFFD first, and so does half an emoji
/// that is written as `\ud83d`. A byte order mark is refused.
///
/// # Errors
/// When the text is not JSON, nests deeper than 128 levels or holds a number too large for an `f64`.
pub fn parse(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    parse_json(&String::from_utf8_lossy(bytes))
}

/// `String(value)`
pub(crate) fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let items = items
                .iter()
                .map(|item| text_of(Some(item)).unwrap_or_default());
            items.collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".to_owned(),
        Value::Null | Value::Bool(_) | Value::Number(_) => stringify(value),
    }
}

/// `String(value)` of what a peer says, or `None` where the original's `??` takes the other side.
pub(crate) fn text_of(value: Option<&Value>) -> Option<String> {
    value.filter(|value| !value.is_null()).map(js_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_bytes_as_node_does() {
        assert_eq!(parse(b"\"a\xFFb\"").unwrap(), json!("a\u{FFFD}b"));
        assert_eq!(parse(br#""\ud83d""#).unwrap(), json!("\u{FFFD}"));
        assert!(parse("\u{FEFF}1".as_bytes()).is_err());
    }

    /// The texts are what `String(value)` gives in Node.
    #[test]
    fn writes_a_value_as_javascript_text() {
        let cases = [
            (json!("a"), "a"),
            (json!(null), "null"),
            (json!(true), "true"),
            (json!(1.0), "1"),
            (json!(1e21), "1e+21"),
            (json!([1, null, ["a", {}], ""]), "1,,a,[object Object],"),
            (json!({ "a": 1 }), "[object Object]"),
        ];
        for (value, expected) in cases {
            assert_eq!(js_string(&value), expected);
        }
        assert_eq!(text_of(Some(&Value::Null)), None);
    }
}
