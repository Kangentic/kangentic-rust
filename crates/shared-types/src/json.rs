//! The shapes JSON has and Rust does not: a key that may be missing or `null`, and a fixed `true`.

use std::fmt;

use serde::de::{Deserialize, Deserializer, Error, Visitor};
use serde::ser::{Serialize, Serializer};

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
}
