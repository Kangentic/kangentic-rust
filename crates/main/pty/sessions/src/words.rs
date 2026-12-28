//! A TypeScript union of fixed words as a Rust enum, and patterns that never change.

/// Declares the enum with each word, and how to read one back.
macro_rules! words {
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
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }

            /// The value with this word.
            #[must_use]
            pub fn from_text(text: &str) -> Option<Self> {
                [$(Self::$variant,)+].into_iter().find(|value| value.as_str() == text)
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
    };
}
pub(crate) use words;

/// A JavaScript pattern of this program's own, compiled once.
macro_rules! fixed_pattern {
    ($source:expr) => {{
        static PATTERN: ::std::sync::LazyLock<::kangentic_agent_common::js_regex::JsRegex> =
            ::std::sync::LazyLock::new(|| {
                ::kangentic_agent_common::js_regex::JsRegex::new($source, "")
            });
        &*PATTERN
    }};
}
pub(crate) use fixed_pattern;
