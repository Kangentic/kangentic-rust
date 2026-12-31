//! A TypeScript union of string literals, as a Rust enum.

use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;

use serde::de::{Deserialize, Deserializer, Error, Visitor};
use serde::ser::{Serialize, Serializer};

/// An enum whose values are fixed texts. `string_enum!` writes it.
pub trait StringEnum: Copy + Eq + Hash + fmt::Debug + 'static {
    /// The enum's name, for an error message.
    const NAME: &'static str;
    /// Every value, in the order the original lists them.
    const ALL: &'static [Self];

    /// The text the value has in JSON.
    fn as_str(self) -> &'static str;

    /// The value with this text, or `None`.
    #[must_use]
    fn from_text(text: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == text)
    }
}

/// A text that is none of an enum's values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{text:?} is not a {name}")]
pub struct UnknownText {
    /// The enum's name.
    pub name: &'static str,
    /// The text that was read.
    pub text: String,
}

/// Declares an enum for a union of string literals, with the text of each value.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $text:literal,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$variant_meta])* #[doc = concat!("`", $text, "`")] $variant,)+
        }

        impl $name {
            /// Every value, in the order the original lists them.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The text the value has in JSON.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl $crate::text_enum::StringEnum for $name {
            const NAME: &'static str = stringify!($name);
            const ALL: &'static [Self] = Self::ALL;

            fn as_str(self) -> &'static str {
                self.as_str()
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                formatter.pad(self.as_str())
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = $crate::text_enum::UnknownText;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                $crate::text_enum::StringEnum::from_text(text).ok_or_else(|| $crate::text_enum::UnknownText {
                    name: stringify!($name),
                    text: text.to_owned(),
                })
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                $crate::text_enum::deserialize_known(deserializer)
            }
        }
    };
}
pub(crate) use string_enum;

/// Declares an enum for a union of string literals of another crate, with the text of each value. That crate needs `serde`.
/// An unknown text is refused with the words of `serde`, where an enum of this crate names itself.
#[macro_export]
macro_rules! text_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $text:literal,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize)]
        pub enum $name {
            $($(#[$variant_meta])* #[doc = concat!("`", $text, "`")] #[serde(rename = $text)] $variant,)+
        }

        impl $name {
            /// Every value, in the order the original lists them.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The text the value has in JSON.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl $crate::StringEnum for $name {
            const NAME: &'static str = stringify!($name);
            const ALL: &'static [Self] = Self::ALL;

            fn as_str(self) -> &'static str {
                self.as_str()
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                formatter.pad(self.as_str())
            }
        }
    };
}

struct TextVisitor<T, F> {
    name: &'static str,
    read: F,
    made: PhantomData<T>,
}

impl<T, F: FnOnce(&str) -> Option<T>> Visitor<'_> for TextVisitor<T, F> {
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the text of a {}", self.name)
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<T, E> {
        let name = self.name;
        (self.read)(text).ok_or_else(|| E::custom(format_args!("{text:?} is not a {name}")))
    }
}

/// Reads one of an enum's own values, and fails on any other text.
pub(crate) fn deserialize_known<'de, D: Deserializer<'de>, T: StringEnum>(
    deserializer: D,
) -> Result<T, D::Error> {
    deserializer.deserialize_str(TextVisitor {
        name: T::NAME,
        read: T::from_text,
        made: PhantomData,
    })
}

/// A value of `T`, or a text `T` does not know, kept as it was read.
///
/// The original reads its files, its database and an agent's output without checking such a text, so a
/// file a newer version wrote, or one edited by hand, still loads, and is written back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OrUnknown<T> {
    /// One of the enum's own values.
    Known(T),
    /// Any other text. [`OrUnknown::from_text`] never puts a known text here.
    Unknown(String),
}

impl<T: StringEnum> OrUnknown<T> {
    /// Reads a text, known or not.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        T::from_text(text).map_or_else(|| Self::Unknown(text.to_owned()), Self::Known)
    }

    /// The enum's own value, or `None` for a text it does not know.
    #[must_use]
    pub fn known(&self) -> Option<T> {
        match self {
            Self::Known(value) => Some(*value),
            Self::Unknown(_) => None,
        }
    }

    /// The text, known or not.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Known(value) => value.as_str(),
            Self::Unknown(text) => text,
        }
    }
}

impl<T: StringEnum> From<T> for OrUnknown<T> {
    fn from(value: T) -> Self {
        Self::Known(value)
    }
}

impl<T: StringEnum> PartialEq<T> for OrUnknown<T> {
    fn eq(&self, other: &T) -> bool {
        self.known() == Some(*other)
    }
}

impl<T: StringEnum> fmt::Display for OrUnknown<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.pad(self.as_str())
    }
}

impl<T: StringEnum> Serialize for OrUnknown<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de, T: StringEnum> Deserialize<'de> for OrUnknown<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(TextVisitor {
            name: T::NAME,
            read: |text: &str| Some(Self::from_text(text)),
            made: PhantomData,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    string_enum! {
        /// A sample.
        pub enum Shade {
            Dark = "dark",
            NearlyLight = "nearly-light",
        }
    }

    #[test]
    fn reads_and_writes_its_own_texts() {
        assert_eq!("nearly-light".parse(), Ok(Shade::NearlyLight));
        assert_eq!(Shade::Dark.to_string(), "dark");
        assert_eq!(
            serde_json::to_string(Shade::ALL).unwrap(),
            r#"["dark","nearly-light"]"#
        );
        let error = serde_json::from_str::<Shade>(r#""blue""#).unwrap_err();
        assert!(
            error.to_string().starts_with(r#""blue" is not a Shade"#),
            "{error}"
        );
        assert_eq!(
            "blue".parse::<Shade>().unwrap_err().to_string(),
            r#""blue" is not a Shade"#
        );
    }

    #[test]
    fn keeps_a_text_it_does_not_know() {
        let read: Vec<OrUnknown<Shade>> = serde_json::from_str(r#"["dark","blue"]"#).unwrap();
        assert_eq!(
            read,
            [Shade::Dark.into(), OrUnknown::Unknown("blue".to_owned())]
        );
        assert!(read[0] == Shade::Dark && read[1] != Shade::Dark);
        assert_eq!(serde_json::to_string(&read).unwrap(), r#"["dark","blue"]"#);
        assert!(serde_json::from_str::<OrUnknown<Shade>>("1").is_err());
    }
}
