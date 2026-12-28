//! JSON for a reader that takes a few fields out of it and drops the rest, such as a line of a conversation.
//!
//! A `serde_json::Value` copies every text and hashes every key. A [`JsonView`] borrows each text that has no escape
//! in it, and holds an object as a list, which is faster to build and to search for the few keys such a record has.

use std::borrow::Cow;
use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// A JSON value that borrows from the text it was read from.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonView<'text> {
    Null,
    Bool(bool),
    Number(Number),
    Text(Cow<'text, str>),
    List(Vec<Self>),
    Object(RecordView<'text>),
}

/// The members of an object, as the text has them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecordView<'text>(Vec<(Cow<'text, str>, JsonView<'text>)>);

/// What `read` answers for the value in `text`, or `None` where `JSON.parse(text)` throws.
///
/// A text cut in the middle of an emoji is written as `"\ud83d"`. JavaScript reads that back, and Rust's text cannot
/// hold it, so such a half reads as U+FFFD.
pub fn read_json<Answer>(text: &str, read: impl FnOnce(&JsonView<'_>) -> Answer) -> Option<Answer> {
    if let Ok(value) = serde_json::from_str(text) {
        return Some(read(&value));
    }
    let whole = without_lone_halves(text)?;
    let value = serde_json::from_str(&whole).ok()?;
    Some(read(&value))
}

/// [`read_json`] for a text that has to hold an object.
pub fn read_record<Answer>(
    text: &str,
    read: impl FnOnce(&RecordView<'_>) -> Answer,
) -> Option<Answer> {
    read_json(text, |value| value.as_object().map(read)).flatten()
}

/// The text with `\ufffd` for each `\uXXXX` that is half a pair. `None` when it has none.
#[must_use]
pub fn without_lone_halves(text: &str) -> Option<String> {
    let unit_at = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut whole = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(found) = text.get(at..).and_then(|rest| rest.find('\\')) {
        at += found;
        at += match (unit_at(at), unit_at(at + 6)) {
            (Some(0xd800..=0xdbff), Some(0xdc00..=0xdfff)) => 12,
            (Some(0xd800..=0xdfff), _) => {
                whole.push_str(&text[copied..at]);
                whole.push_str("\\ufffd");
                copied = at + 6;
                6
            }
            // Any other escape. What follows the `\` can be a `\` too.
            _ => 2,
        };
    }
    (copied > 0).then(|| whole + &text[copied..])
}

impl<'text> JsonView<'text> {
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(number) => number.as_f64(),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_object(&self) -> Option<&RecordView<'text>> {
        match self {
            Self::Object(record) => Some(record),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    /// The same value with its own texts.
    #[must_use]
    pub fn to_value(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(value) => Value::Bool(*value),
            Self::Number(number) => Value::Number(number.clone()),
            Self::Text(text) => Value::String(text.clone().into_owned()),
            Self::List(items) => items.iter().map(Self::to_value).collect(),
            Self::Object(record) => Value::Object(record.to_map()),
        }
    }
}

impl<'text> RecordView<'text> {
    /// `record[key]`. Of two members with one key, JavaScript keeps the last.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&JsonView<'text>> {
        self.0
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// `typeof record[key] === 'string' ? record[key] : undefined`
    #[must_use]
    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_str()
    }

    /// [`Self::text`], when it is not empty.
    #[must_use]
    pub fn filled_text(&self, key: &str) -> Option<&str> {
        self.text(key).filter(|text| !text.is_empty())
    }

    /// `isRecord(record[key]) ? record[key] : undefined`
    #[must_use]
    pub fn object(&self, key: &str) -> Option<&Self> {
        self.get(key)?.as_object()
    }

    /// `Array.isArray(record[key]) ? record[key] : undefined`
    #[must_use]
    pub fn list(&self, key: &str) -> Option<&[JsonView<'text>]> {
        self.get(key)?.as_list()
    }

    /// `typeof record[key] === 'number' ? record[key] : undefined`
    #[must_use]
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.as_f64()
    }

    /// `record[key] === true`
    #[must_use]
    pub fn is_true(&self, key: &str) -> bool {
        matches!(self.get(key), Some(JsonView::Bool(true)))
    }

    /// The members as the text has them, one with a repeated key too.
    pub fn members(&self) -> impl Iterator<Item = (&str, &JsonView<'text>)> {
        self.0.iter().map(|(key, value)| (&**key, value))
    }

    /// The same members with their own texts.
    #[must_use]
    pub fn to_map(&self) -> Map<String, Value> {
        let members = self.0.iter();
        members
            .map(|(key, value)| (key.clone().into_owned(), value.to_value()))
            .collect()
    }
}

impl<'de> Deserialize<'de> for JsonView<'de> {
    fn deserialize<Source: Deserializer<'de>>(source: Source) -> Result<Self, Source::Error> {
        source.deserialize_any(ViewVisitor)
    }
}

struct ViewVisitor;

impl<'de> Visitor<'de> for ViewVisitor {
    type Value = JsonView<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_unit<Error>(self) -> Result<Self::Value, Error> {
        Ok(JsonView::Null)
    }

    fn visit_bool<Error>(self, value: bool) -> Result<Self::Value, Error> {
        Ok(JsonView::Bool(value))
    }

    fn visit_i64<Error>(self, value: i64) -> Result<Self::Value, Error> {
        Ok(JsonView::Number(value.into()))
    }

    fn visit_u64<Error>(self, value: u64) -> Result<Self::Value, Error> {
        Ok(JsonView::Number(value.into()))
    }

    fn visit_f64<Error>(self, value: f64) -> Result<Self::Value, Error> {
        Ok(Number::from_f64(value).map_or(JsonView::Null, JsonView::Number))
    }

    fn visit_borrowed_str<Error>(self, value: &'de str) -> Result<Self::Value, Error> {
        Ok(JsonView::Text(Cow::Borrowed(value)))
    }

    fn visit_str<Error>(self, value: &str) -> Result<Self::Value, Error> {
        Ok(JsonView::Text(Cow::Owned(value.to_owned())))
    }

    fn visit_seq<Items: SeqAccess<'de>>(
        self,
        mut items: Items,
    ) -> Result<Self::Value, Items::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element()? {
            list.push(item);
        }
        Ok(JsonView::List(list))
    }

    fn visit_map<Members: MapAccess<'de>>(
        self,
        mut members: Members,
    ) -> Result<Self::Value, Members::Error> {
        let mut record = Vec::new();
        while let Some((Key(key), value)) = members.next_entry()? {
            record.push((key, value));
        }
        Ok(JsonView::Object(RecordView(record)))
    }
}

/// `Cow` reads itself as a text of its own, and a key hardly ever has an escape in it.
struct Key<'text>(Cow<'text, str>);

impl<'de> Deserialize<'de> for Key<'de> {
    fn deserialize<Source: Deserializer<'de>>(source: Source) -> Result<Self, Source::Error> {
        struct KeyVisitor;
        impl<'de> Visitor<'de> for KeyVisitor {
            type Value = Key<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a key")
            }

            fn visit_borrowed_str<Error>(self, key: &'de str) -> Result<Self::Value, Error> {
                Ok(Key(Cow::Borrowed(key)))
            }

            fn visit_str<Error>(self, key: &str) -> Result<Self::Value, Error> {
                Ok(Key(Cow::Owned(key.to_owned())))
            }
        }
        source.deserialize_str(KeyVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn values() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            "[a-c0-2\"\\\\\n\u{e9}\u{1f680}]{0,6}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 40, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(Value::from),
                prop::collection::vec(("[a-c0-2\"\\\\]{0,2}", inner), 0..6)
                    .prop_map(|members| Value::Object(members.into_iter().collect())),
            ]
        })
    }

    /// A piece of a JSON text, and the UTF-16 units JavaScript reads it as.
    const PIECES: [(&str, &[u16]); 9] = [
        ("\\ud83d", &[0xd83d]),
        ("\\uDE00", &[0xde00]),
        ("\\u00e9", &[0xe9]),
        ("\\\\", &[0x5c]),
        ("\\n", &[0xa]),
        ("ud83d", &[0x75, 0x64, 0x38, 0x33, 0x64]),
        ("é", &[0xe9]),
        ("🚀", &[0xd83d, 0xde80]),
        (" ", &[0x20]),
    ];

    proptest! {
        #[test]
        fn reads_every_half_as_one_unknown_character(
            pieces in prop::collection::vec(prop::sample::select(&PIECES[..]), 0..8),
        ) {
            let written: String = pieces.iter().map(|(written, _)| *written).collect();
            let units: Vec<u16> = pieces.iter().flat_map(|(_, units)| *units).copied().collect();
            let read = String::from_utf16_lossy(&units);
            let text = format!("{{ \"{written}\": [\"{written}\"] }}");
            prop_assert_eq!(read_json(&text, |value| value.to_value()), Some(json!({ read.as_str(): [read] })));
        }

        #[test]
        fn reads_what_a_value_reads(value in values()) {
            let text = value.to_string();
            prop_assert_eq!(read_json(&text, |value| value.to_value()), Some(value));
        }

        /// Broken JSON is refused by both.
        #[test]
        fn refuses_what_a_value_refuses(text in "[\\[\\]{}\",:a0 \\\\u-]{0,12}") {
            let value: Option<Value> = serde_json::from_str(&text).ok();
            prop_assert_eq!(serde_json::from_str::<JsonView<'_>>(&text).ok().map(|view| view.to_value()), value);
        }
    }

    #[test]
    fn borrows_a_text_with_no_escape() {
        let text = r#"{"a":"plain","b":"two\nlines","a":"last"}"#;
        let JsonView::Object(record) = serde_json::from_str(text).unwrap() else {
            panic!("an object");
        };
        assert!(matches!(
            record.get("a"),
            Some(JsonView::Text(Cow::Borrowed("last")))
        ));
        assert_eq!(record.text("b"), Some("two\nlines"));
        assert_eq!(
            record.to_map(),
            *json!({ "a": "last", "b": "two\nlines" })
                .as_object()
                .unwrap()
        );
    }

    #[test]
    fn reads_half_an_emoji_wherever_it_is() {
        let halves =
            r#"["\ud83d", "\ud83d\ude00", "\\ud83d", "\ude00x", "\ud83d\u0041", {"\ud83d": 1}]"#;
        let read =
            json!(["\u{fffd}", "😀", "\\ud83d", "\u{fffd}x", "\u{fffd}A", { "\u{fffd}": 1 }]);
        assert_eq!(read_json(halves, |value| value.to_value()), Some(read));
    }
}
