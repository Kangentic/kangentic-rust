//! What JavaScript does with JSON and text, where Rust's libraries do something else.

use serde_json::{Map, Number, Value};

/// The largest whole number JavaScript holds exactly.
pub(crate) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// `JSON.parse`, or `None` where it throws.
///
/// Three differences remain. Text nested more than 127 levels deep is refused, and so is a number too
/// large for a double, such as `1e999`. Half of a surrogate pair reads as U+FFFD, because Rust text
/// cannot hold it.
pub(crate) fn parse_json(body: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(body);
    let value = serde_json::from_str(&text)
        .ok()
        .or_else(|| serde_json::from_str(&without_lone_surrogates(&text)?).ok())?;
    Some(normalized(value))
}

/// `text` with every `\uD83D` that has no partner written as `\uFFFD`, or `None` when it has none.
fn without_lone_surrogates(text: &str) -> Option<String> {
    let unit = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut fixed = String::with_capacity(text.len());
    let mut found = false;
    let mut rest = 0;
    while let Some(offset) = text.get(rest..).and_then(|tail| tail.find('\\')) {
        let at = rest + offset;
        fixed.push_str(&text[rest..at]);
        let length = match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                found = true;
                fixed.push_str("\\uFFFD");
                rest = at + 6;
                continue;
            }
            _ => 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
        };
        fixed.push_str(&text[at..at + length]);
        rest = at + length;
    }
    fixed.push_str(&text[rest..]);
    found.then_some(fixed)
}

/// A value as JavaScript holds it: every number a double, and number-like keys first, in order.
fn normalized(value: Value) -> Value {
    match value {
        Value::Number(number) => Value::Number(normalized_number(number)),
        Value::Array(items) => Value::Array(items.into_iter().map(normalized).collect()),
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members
                .into_iter()
                .map(|(key, member)| (key, normalized(member)))
                .collect();
            // A stable sort, so the other keys keep their order.
            members.sort_by_key(|(key, _)| array_index(key).map_or(u64::MAX, u64::from));
            Value::Object(members.into_iter().collect())
        }
        other => other,
    }
}

/// The number a key stands for when JavaScript sorts it to the front: `0` to `4294967294`.
fn array_index(key: &str) -> Option<u32> {
    let is_plain = key == "0" || !key.starts_with(['0', '+']);
    let index = key.parse().ok().filter(|_| is_plain)?;
    (index != u32::MAX).then_some(index)
}

fn normalized_number(number: Number) -> Number {
    number.as_f64().map_or(number, number_of)
}

/// A double as JSON, whole numbers without a decimal point.
///
/// Past 2^53 JavaScript writes the fewest digits that name the double, and fills up with zeros. Two
/// ranges are written another way here, with the same value: from 2^64, and below 0.00001.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a whole number up to MAX_SAFE_INTEGER converts exactly"
)]
pub(crate) fn number_of(double: f64) -> Number {
    if double.fract() == 0.0 {
        if double.abs() <= MAX_SAFE_INTEGER {
            return Number::from(double as i64);
        }
        let digits = double.to_string();
        let whole = digits.parse::<i64>().map(Number::from);
        if let Ok(whole) = whole.or_else(|_| digits.parse::<u64>().map(Number::from)) {
            return whole;
        }
    }
    Number::from_f64(double).unwrap_or_else(|| Number::from(0))
}

/// `===` for two JSON values that are not lists or objects.
pub(crate) fn same_primitive(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        _ => left == right,
    }
}

/// `String.prototype.trim`. It strips U+FEFF, which Rust does not, and keeps U+0085.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(|character: char| {
        character == '\u{FEFF}' || (character.is_whitespace() && character != '\u{85}')
    })
}

/// Whether this is the one key zod never copies.
pub(crate) fn is_prototype_key(key: &str) -> bool {
    key == "__proto__"
}

/// Names every JavaScript object answers to, so the app finds something under them that is no tool.
pub(crate) const OBJECT_MEMBERS: [&str; 12] = [
    "constructor",
    "__defineGetter__",
    "__defineSetter__",
    "hasOwnProperty",
    "__lookupGetter__",
    "__lookupSetter__",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toString",
    "valueOf",
    "__proto__",
    "toLocaleString",
];

/// An object from pairs, in their order.
pub(crate) fn object<const N: usize>(members: [(&str, Value); N]) -> Map<String, Value> {
    members
        .into_iter()
        .map(|(key, member)| (key.to_owned(), member))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comparing;
    use proptest::prelude::*;
    use serde_json::json;

    fn read(text: &str) -> Option<String> {
        parse_json(text.as_bytes()).map(|value| value.to_string())
    }

    /// The right side of each is what `JSON.stringify(JSON.parse(text))` prints in Node 24.
    #[test]
    fn reads_json_as_javascript_does() {
        for (text, printed) in [
            ("[1.0,1e3,-0,-0.0,0.5]", "[1,1000,0,0,0.5]"),
            ("[9007199254740993]", "[9007199254740992]"),
            (
                "[4611686018427387904,-4611686018427387904,1e19]",
                "[4611686018427388000,-4611686018427388000,10000000000000000000]",
            ),
            (
                r#"{"b":1,"10":2,"9":3,"01":4,"a":5}"#,
                r#"{"9":3,"10":2,"b":1,"01":4,"a":5}"#,
            ),
            (r#"{"a":1,"b":2,"a":3}"#, r#"{"a":3,"b":2}"#),
            (
                r#"{"4294967295":1,"4294967294":2}"#,
                r#"{"4294967294":2,"4294967295":1}"#,
            ),
            (r#"{"+1":1,"0":2,"00":3}"#, r#"{"0":2,"+1":1,"00":3}"#),
        ] {
            assert_eq!(read(text).as_deref(), Some(printed));
        }
    }

    #[test]
    fn reads_half_a_surrogate_pair_as_a_replacement_character() {
        assert_eq!(read(r#""a\ud83db""#).as_deref(), Some("\"a\u{FFFD}b\""));
        assert_eq!(
            read(r#""\ude00\ud83d\ude00""#).as_deref(),
            Some("\"\u{FFFD}\u{1F600}\"")
        );
        assert_eq!(
            read(r#""\\ud83d\ud83d""#).as_deref(),
            Some("\"\\\\ud83d\u{FFFD}\"")
        );
    }

    /// What the app makes of the bytes of a body, broken ones and bytes that are no text among them.
    #[test]
    fn reads_a_body_as_the_app_does() {
        let answered: Vec<_> = comparing::cases("bodies")
            .into_iter()
            .map(|case| {
                let body = match case.argument::<Value>(0) {
                    Value::String(text) => text.into_bytes(),
                    bytes => serde_json::from_value(bytes).unwrap(),
                };
                let value = parse_json(&body).map(|value| json!({ "value": value }));
                (case, value.unwrap_or_default())
            })
            .collect();
        comparing::assert_all_return(&answered);
    }

    proptest! {
        #[test]
        fn never_panics_on_any_text(text in "[\\\\u{d8def0-9\"\\[\\],:é ]{0,40}") {
            let _ = parse_json(text.as_bytes());
        }
    }
}
