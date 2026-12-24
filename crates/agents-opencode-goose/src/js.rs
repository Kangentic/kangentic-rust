//! Where JavaScript answers differently from Rust, beside what `kangentic_shared_domain::js` has.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_types::Number;
use serde_json::{Map, Value};

pub(crate) use kangentic_shared_domain::js::{length, trim};

/// `JSON.parse(text)`, or `None` where it throws.
///
/// A text cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads that back and `serde_json`
/// refuses the whole document, so such a half is read as U+FFFD.
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&without_lone_halves(text)))
        .ok()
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

/// `numberOrNull(value)` and every `typeof value === 'number'` on read JSON, which holds no other number.
pub(crate) fn number(value: Option<&Value>) -> Option<Number> {
    value.and_then(Value::as_f64).map(Number::new)
}

/// A text that is not empty.
pub(crate) fn full_text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|text| !text.is_empty())
}

/// A member that is an object, or an empty one: `isRecord(value) ? value : {}`.
pub(crate) fn record<'value>(members: &'value Map<String, Value>, name: &str) -> &'value Map<String, Value> {
    static EMPTY: LazyLock<Map<String, Value>> = LazyLock::new(Map::new);
    members.get(name).and_then(Value::as_object).unwrap_or(&EMPTY)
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
}
