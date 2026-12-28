//! The few places where JavaScript's own functions answer differently from Rust's, past what
//! `kangentic_shared_domain::js` has.

use jiff::Timestamp;
use jiff::tz::TimeZone;
pub(crate) use kangentic_shared_domain::js::{SPACE, is_space, stringify_pretty, trim};
use kangentic_shared_domain::js::{parse_date, parse_int, to_iso_string};
use serde_json::{Map, Value};

/// `text.slice(0, units)`. A cut through an emoji leaves half of one, which reads as U+FFFD here. The shared
/// one drops it, and what is sent would be one character shorter.
pub(crate) fn first_units(text: &str, units: usize) -> String {
    let kept: Vec<u16> = text.encode_utf16().take(units).collect();
    String::from_utf16_lossy(&kept)
}

/// `Number.parseInt(text, 10) || 0`
pub(crate) fn parse_int_or_zero(text: &str) -> f64 {
    parse_int(text).unwrap_or(0.0)
}

/// Whether `if (value)` holds. A missing value is `undefined`.
pub(crate) fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

/// `new Date(milliseconds).toISOString()`. A time no date can hold, which the original throws on, gives
/// the last one that has a date.
pub(crate) fn iso_time(milliseconds: i64) -> String {
    to_iso_string(Timestamp::from_millisecond(milliseconds).unwrap_or(Timestamp::MAX))
}

/// `Date.parse(text)` for a time the app wrote, which always names UTC.
pub(crate) fn parse_iso_time(text: &str) -> Option<i64> {
    parse_date(text, &TimeZone::UTC)
}

/// A member of a value that may not be an object.
pub(crate) fn text_member<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

/// An object from its members in order, without the ones that are `undefined`.
pub(crate) fn object<const COUNT: usize>(members: [(&str, Option<Value>); COUNT]) -> Value {
    let members = members.into_iter();
    Value::Object(
        members
            .filter_map(|(name, value)| Some((name.to_owned(), value?)))
            .collect::<Map<String, Value>>(),
    )
}
