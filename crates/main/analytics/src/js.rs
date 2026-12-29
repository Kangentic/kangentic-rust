//! The few places where JavaScript's own functions answer differently from Rust's, past what
//! `kangentic_shared_domain::js` has.

use jiff::Timestamp;
use jiff::tz::TimeZone;
pub(crate) use kangentic_shared_domain::js::is_truthy_if_any as is_truthy;
pub use kangentic_shared_domain::js::{
    SPACE, cut_to_string as first_units, is_space, stringify_pretty, trim,
};
use kangentic_shared_domain::js::{parse_date, parse_int, to_iso_string};
use serde_json::{Map, Value};

/// `Number.parseInt(text, 10) || 0`
pub(crate) fn parse_int_or_zero(text: &str) -> f64 {
    parse_int(text).unwrap_or(0.0)
}

/// `new Date(milliseconds).toISOString()`. A time no date can hold, which the original throws on, gives
/// the last one that has a date.
pub fn iso_time(milliseconds: i64) -> String {
    to_iso_string(Timestamp::from_millisecond(milliseconds).unwrap_or(Timestamp::MAX))
}

/// `Date.parse(text)` for a time the app wrote, which always names UTC.
pub fn parse_iso_time(text: &str) -> Option<i64> {
    parse_date(text, &TimeZone::UTC)
}

/// A member of a value that may not be an object.
pub fn text_member<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

/// An object from its members in order, without the ones that are `undefined`.
pub fn object<const COUNT: usize>(members: [(&str, Option<Value>); COUNT]) -> Value {
    let members = members.into_iter();
    Value::Object(
        members
            .filter_map(|(name, value)| Some((name.to_owned(), value?)))
            .collect::<Map<String, Value>>(),
    )
}
