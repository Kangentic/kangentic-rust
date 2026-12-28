//! The shapes JSON has and Rust does not: a key that may be missing or `null`, a fixed `true`, bytes, a
//! secret, and a row that does not fit its type.

use std::fmt;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::de::{Deserialize, Deserializer, Error, Visitor};
use serde::ser::{Serialize, Serializer};
use serde_json::Value;

/// Reads a key that is there, `null` included, so a missing key stays apart from a `null` one.
///
/// For a field that is an `Option<Option<T>>` with a serde default: `None` is a missing key, `Some(None)`
/// is `null`.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Reads a key that has to be there and may be `null`. Plain serde reads a missing key as `None` too.
pub(crate) fn required<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    T::deserialize(deserializer)
}

/// The TypeScript type `true` or `false`: one fixed answer, which tells the members of a union apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Is<const VALUE: bool>;

impl<const VALUE: bool> Serialize for Is<VALUE> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(VALUE)
    }
}

impl<'de, const VALUE: bool> Deserialize<'de> for Is<VALUE> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fixed<const VALUE: bool>;

        impl<const VALUE: bool> Visitor<'_> for Fixed<VALUE> {
            type Value = Is<VALUE>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{VALUE}")
            }

            fn visit_bool<E: Error>(self, value: bool) -> Result<Is<VALUE>, E> {
                if value == VALUE {
                    Ok(Is)
                } else {
                    Err(E::custom(format_args!("{value} instead of {VALUE}")))
                }
            }
        }

        deserializer.deserialize_bool(Fixed)
    }
}

/// A password, a token or an API key. JSON holds its text, and `Debug` never shows it, so a log line or an
/// error that prints the message around it does not leak it.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(text)
    }
}

/// JSON that was kept as it was read and may hold a [`Secret`]. `Debug` never shows it.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SecretValue(pub Value);

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretValue(..)")
    }
}

/// Bytes in a message, written as base64 text.
///
/// The original sends a `Uint8Array` or an `ArrayBuffer` without JSON, and JSON has no form of its own for
/// one. A list of numbers takes about four characters a byte, and base64 takes four for three.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl fmt::Debug for Bytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Bytes({} bytes)", self.0.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64_STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Encoded;

        impl Visitor<'_> for Encoded {
            type Value = Bytes;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("base64 text")
            }

            fn visit_str<E: Error>(self, text: &str) -> Result<Bytes, E> {
                BASE64_STANDARD.decode(text).map(Bytes).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Encoded)
    }
}

/// A row of a file people edit by hand: read as its type, or kept as it was read when it does not fit.
///
/// The original reads such a file one value at a time and skips or repairs a bad one with a warning. So one
/// bad row must not refuse the whole file, and must not be lost when the file is written back.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum OrValue<T> {
    Read(T),
    Unknown(Value),
}

impl<T> OrValue<T> {
    /// The row, when it fits its type.
    #[must_use]
    pub fn read(&self) -> Option<&T> {
        match self {
            Self::Read(row) => Some(row),
            Self::Unknown(_) => None,
        }
    }
}

impl<T> From<T> for OrValue<T> {
    fn from(row: T) -> Self {
        Self::Read(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Sample {
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        note: Option<Option<String>>,
        #[serde(deserialize_with = "required")]
        parent: Option<String>,
        ok: Is<true>,
    }

    #[test]
    fn tells_a_missing_key_from_null() {
        for text in [
            r#"{"parent":null,"ok":true}"#,
            r#"{"note":null,"parent":"a","ok":true}"#,
            r#"{"note":"b","parent":"a","ok":true}"#,
        ] {
            let read: Sample = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&read).unwrap(), text);
        }
    }

    #[test]
    fn refuses_a_missing_required_key_and_the_other_boolean() {
        assert!(serde_json::from_str::<Sample>(r#"{"ok":true}"#).is_err());
        assert!(serde_json::from_str::<Sample>(r#"{"parent":null,"ok":false}"#).is_err());
    }

    #[test]
    fn a_secret_is_written_and_never_printed() {
        let secret: Secret = serde_json::from_str(r#""hunter2""#).unwrap();
        assert_eq!(serde_json::to_string(&secret).unwrap(), r#""hunter2""#);
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        let kept: SecretValue = serde_json::from_str(r#"{"password":"hunter2"}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&kept).unwrap(),
            r#"{"password":"hunter2"}"#
        );
        assert_eq!(format!("{kept:?}"), "SecretValue(..)");
    }

    #[test]
    fn bytes_are_base64_text() {
        for (bytes, text) in [
            (vec![], r#""""#),
            (vec![0], r#""AA==""#),
            (vec![251, 255, 0], r#""+/8A""#),
        ] {
            let bytes = Bytes(bytes);
            assert_eq!(serde_json::to_string(&bytes).unwrap(), text);
            assert_eq!(serde_json::from_str::<Bytes>(text).unwrap(), bytes);
        }
        assert!(serde_json::from_str::<Bytes>(r#""not base64!""#).is_err());
        assert!(serde_json::from_str::<Bytes>("[0]").is_err());
        assert_eq!(format!("{:?}", Bytes(vec![1, 2])), "Bytes(2 bytes)");
    }

    #[test]
    fn a_row_that_does_not_fit_is_kept() {
        let text = r#"[{"parent":null,"ok":true},{"parent":5},"text"]"#;
        let rows: Vec<OrValue<Sample>> = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&rows).unwrap(), text);
        let fits: Vec<bool> = rows.iter().map(|row| row.read().is_some()).collect();
        assert_eq!(fits, [true, false, false]);
    }
}
