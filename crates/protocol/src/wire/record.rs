//! Reading the members of a JSON object that came from the other side.
//!
//! A missing member and one that is `null` are different things here, as they are in the original.

use serde_json::{Map, Value};

/// A payload that does not have the shape its message needs. The text is the original's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PayloadError(String);

impl PayloadError {
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

pub(crate) type Record = Map<String, Value>;

pub(crate) fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

pub(crate) fn filled_text(value: &Value) -> Option<String> {
    text(value).filter(|text| !text.is_empty())
}

/// A list that holds only texts.
pub(crate) fn texts(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(text).collect()
}

/// A whole number from 0. One past `u64` is read as the largest, where the original keeps its `f64`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is whole and not negative, and a cast stops at the largest u64"
)]
pub(crate) fn whole(value: &Value) -> Option<u64> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number >= 0.0).then_some(number as u64)
}

/// A whole number from 1.
pub(crate) fn count_from_one(value: &Value) -> Option<u64> {
    whole(value).filter(|number| *number >= 1)
}

/// A whole number from 0 that an `f64` holds exactly.
pub(crate) fn safe_whole(value: &Value) -> Option<u64> {
    const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
    whole(value).filter(|number| *number <= MAX_SAFE_INTEGER)
}

/// Reads a text as one of a [`wire_enum`]'s variants.
pub(crate) fn named<T>(from_wire: fn(&str) -> Option<T>) -> impl Fn(&Value) -> Option<T> {
    move |value| from_wire(value.as_str()?)
}

/// `value` as an object, or an error that says `subject` has to be one.
pub(crate) fn record<'a>(value: &'a Value, subject: &str) -> Result<&'a Record, PayloadError> {
    value
        .as_object()
        .ok_or_else(|| PayloadError::new(format!("{subject} must be an object")))
}

/// The member as a list, or `error` when it is missing or is no list.
pub(crate) fn required_list<'a>(
    payload: &'a Record,
    field: &str,
    error: &str,
) -> Result<&'a [Value], PayloadError> {
    let values = payload.get(field).and_then(Value::as_array);
    values
        .map(Vec::as_slice)
        .ok_or_else(|| PayloadError::new(error))
}

pub(crate) trait Fields {
    /// The member, or `None` when it is missing or `read` refuses it.
    fn lenient<T>(&self, field: &str, read: impl FnOnce(&Value) -> Option<T>) -> Option<T>;

    /// The member, or `error` when it is missing or `read` refuses it.
    fn required<T>(
        &self,
        field: &str,
        read: impl FnOnce(&Value) -> Option<T>,
        error: &str,
    ) -> Result<T, PayloadError>;

    /// The member, `None` when it is missing, or `error` when `read` refuses it.
    fn optional<T>(
        &self,
        field: &str,
        read: impl FnOnce(&Value) -> Option<T>,
        error: &str,
    ) -> Result<Option<T>, PayloadError>;

    fn string(&self, field: &str, context: &str) -> Result<String, PayloadError>;
    fn number(&self, field: &str, context: &str) -> Result<f64, PayloadError>;
    fn boolean(&self, field: &str, context: &str) -> Result<bool, PayloadError>;
}

fn missing(context: &str, kind: &str, field: &str) -> PayloadError {
    PayloadError::new(format!("{context} is missing a {kind} \"{field}\""))
}

impl Fields for Record {
    fn lenient<T>(&self, field: &str, read: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        self.get(field).and_then(read)
    }

    fn required<T>(
        &self,
        field: &str,
        read: impl FnOnce(&Value) -> Option<T>,
        error: &str,
    ) -> Result<T, PayloadError> {
        self.lenient(field, read)
            .ok_or_else(|| PayloadError::new(error))
    }

    fn optional<T>(
        &self,
        field: &str,
        read: impl FnOnce(&Value) -> Option<T>,
        error: &str,
    ) -> Result<Option<T>, PayloadError> {
        self.get(field)
            .map(|value| read(value).ok_or_else(|| PayloadError::new(error)))
            .transpose()
    }

    fn string(&self, field: &str, context: &str) -> Result<String, PayloadError> {
        self.lenient(field, text)
            .ok_or_else(|| missing(context, "string", field))
    }

    fn number(&self, field: &str, context: &str) -> Result<f64, PayloadError> {
        self.lenient(field, Value::as_f64)
            .ok_or_else(|| missing(context, "number", field))
    }

    fn boolean(&self, field: &str, context: &str) -> Result<bool, PayloadError> {
        self.lenient(field, Value::as_bool)
            .ok_or_else(|| missing(context, "boolean", field))
    }
}
