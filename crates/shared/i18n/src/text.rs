//! Fills a message's placeholders, plurals and choices, the way Lingui's `interpolate` does.

use std::borrow::Cow;

use crate::icu_message::{self, Part};
use crate::numbers::{format_number, js_number, plural_form};
use crate::{Locale, Message, language};

/// What a placeholder stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `{name}` shows it as JavaScript writes a number, `1234.5`. Only a plural's `#` groups the
    /// digits. Where a screen shows `1,234`, hand over the text of `format_number`, in the language
    /// the original names there.
    Number(f64),
    Text(Cow<'static, str>),
    /// Shows nothing.
    Missing,
}

macro_rules! value_from_number {
    ($($number:ty),*) => {$(
        impl From<$number> for Value {
            fn from(number: $number) -> Self {
                Self::Number(number as f64)
            }
        }
    )*};
}
value_from_number!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, f64);

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text.into())
    }
}

impl From<&String> for Value {
    fn from(text: &String) -> Self {
        Self::Text(text.clone().into())
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned().into())
    }
}

impl From<Cow<'_, str>> for Value {
    fn from(text: Cow<'_, str>) -> Self {
        Self::Text(text.into_owned().into())
    }
}

impl<Inner: Into<Self>> From<Option<Inner>> for Value {
    fn from(value: Option<Inner>) -> Self {
        value.map_or(Self::Missing, Into::into)
    }
}

impl Value {
    /// `String(value)`. `None` for a missing one, which a text leaves out.
    fn shown(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Number(number) => Some(js_number(*number).into()),
            Self::Text(text) => Some(text.as_ref().into()),
            Self::Missing => None,
        }
    }

    /// `value - 0`, which is how Lingui makes a number of what a plural is given.
    fn number(&self) -> f64 {
        match self {
            Self::Number(number) => *number,
            Self::Text(text) => number_from_text(text),
            Self::Missing => f64::NAN,
        }
    }
}

/// `Number(text)`, as JavaScript reads it.
fn number_from_text(text: &str) -> f64 {
    // JavaScript's white space has U+FEFF and not U+0085. Rust's has it the other way round.
    let text = text.trim_matches(|character: char| {
        character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
    });
    let radix = match text.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => {
            return match text {
                "" => 0.0,
                "Infinity" | "+Infinity" => f64::INFINITY,
                "-Infinity" => f64::NEG_INFINITY,
                // Rust also reads `inf` and `nan`, which JavaScript does not.
                _ if text.ends_with(|last: char| last.is_ascii_digit() || last == '.') => {
                    text.parse().unwrap_or(f64::NAN)
                }
                _ => f64::NAN,
            };
        }
    };
    let digits = &text[2..];
    if digits.is_empty() {
        return f64::NAN;
    }
    digits
        .chars()
        .try_fold(0.0, |number, digit| {
            Some(number * f64::from(radix) + f64::from(digit.to_digit(radix)?))
        })
        .unwrap_or(f64::NAN)
}

/// A message with its values, in no language yet. Make one with [`text!`](crate::text!).
///
/// It has no `Display`, because who reads it decides the language.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    message: Message,
    values: Vec<(&'static str, Value)>,
}

impl Text {
    #[doc(hidden)]
    #[must_use]
    pub fn new(message: Message, values: Vec<(&'static str, Value)>) -> Self {
        Self { message, values }
    }

    /// In the language the app runs in.
    #[must_use]
    pub fn show(&self) -> String {
        self.in_language(language())
    }

    /// In English, for a text an agent reads or a log keeps.
    #[must_use]
    pub fn english(&self) -> String {
        self.in_language(Locale::En)
    }

    #[must_use]
    pub fn in_language(&self, locale: Locale) -> String {
        fill(self.message.pattern(locale), locale, &self.values)
    }
}

impl From<Message> for Text {
    fn from(message: Message) -> Self {
        Self::new(message, Vec::new())
    }
}

pub(crate) fn fill(pattern: &str, locale: Locale, values: &[(&str, Value)]) -> String {
    // Most texts have nothing to fill in or to unquote.
    if !pattern.contains(['{', '}', '\'', '\\']) {
        return pattern.to_owned();
    }
    // The build parsed every pattern in the catalogs, so this always parses. Lingui shows a message
    // it cannot parse as it stands.
    let Ok(parts) = icu_message::parse(pattern) else {
        return pattern.to_owned();
    };
    let mut filled = String::with_capacity(pattern.len());
    fill_parts(&parts, locale, values, None, &mut filled);
    filled
}

fn fill_parts(
    parts: &[Part<'_>],
    locale: Locale,
    values: &[(&str, Value)],
    count: Option<f64>,
    filled: &mut String,
) {
    let value_of = |name: &str| {
        values
            .iter()
            .find(|(given, _)| *given == name)
            .map_or(&Value::Missing, |(_, value)| value)
    };
    for part in parts {
        match part {
            Part::Text(text) => filled.push_str(text),
            Part::Count => {
                if let Some(count) = count {
                    filled.push_str(&format_number(locale, count));
                }
            }
            Part::Value(name) => {
                if let Some(text) = value_of(name).shown() {
                    filled.push_str(&text);
                }
            }
            Part::Plural { name, cases } => {
                let value = value_of(name);
                let count = value.number();
                let exact = value.shown().and_then(|shown| case(cases, &shown));
                let chosen = exact.or_else(|| case(cases, plural_form(locale, count)));
                if let Some(parts) = chosen.or_else(|| case(cases, "other")) {
                    fill_parts(parts, locale, values, Some(count), filled);
                }
            }
            Part::Select { name, cases } => {
                let chosen = value_of(name).shown().and_then(|shown| case(cases, &shown));
                if let Some(parts) = chosen.or_else(|| case(cases, "other")) {
                    fill_parts(parts, locale, values, None, filled);
                }
            }
        }
    }
}

fn case<'cases, 'message>(
    cases: &'cases [(&'message str, Vec<Part<'message>>)],
    key: &str,
) -> Option<&'cases [Part<'message>]> {
    cases
        .iter()
        .find(|(case, _)| *case == key)
        .map(|(_, parts)| parts.as_slice())
}
