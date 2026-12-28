//! The hook payload on a line of the hook log.

use std::fmt;

use serde::de::{Deserializer, Error, IgnoredAny, MapAccess, Visitor};

/// A line's `hookContext`, when it is a text and the line is whole.
///
/// The hook script cuts that text at 2,048 UTF-16 units, which can leave half an emoji at its end.
/// `JSON.parse` reads the half and Rust text cannot hold it, so it becomes U+FFFD here.
pub(super) fn hook_context_of(line: &str) -> Option<String> {
    // Read as bytes, a text may hold a line break or a tab as it is. `JSON.parse` refuses that, and so does
    // this first look.
    serde_json::from_str::<IgnoredAny>(line).ok()?;
    let mut reader = serde_json::Deserializer::from_str(line);
    reader.deserialize_map(LineVisitor).ok()?
}

struct LineVisitor;

impl<'de> Visitor<'de> for LineVisitor {
    type Value = Option<String>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<Members: MapAccess<'de>>(
        self,
        mut members: Members,
    ) -> Result<Self::Value, Members::Error> {
        let mut context = None;
        while let Some(Text(name)) = members.next_key()? {
            if name == "hookContext" {
                context = Some(members.next_value::<Text>()?.0);
            } else {
                members.next_value::<IgnoredAny>()?;
            }
        }
        Ok(context)
    }
}

/// A JSON text, read as bytes, because `serde_json` refuses half an emoji in a `String`.
struct Text(String);

impl<'de> serde::Deserialize<'de> for Text {
    fn deserialize<Source: Deserializer<'de>>(source: Source) -> Result<Self, Source::Error> {
        source.deserialize_bytes(TextVisitor)
    }
}

struct TextVisitor;

impl Visitor<'_> for TextVisitor {
    type Value = Text;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a text")
    }

    fn visit_bytes<Failure: Error>(self, bytes: &[u8]) -> Result<Text, Failure> {
        let mut text = String::with_capacity(bytes.len());
        for chunk in bytes.utf8_chunks() {
            text.push_str(chunk.valid());
            // Half an emoji is three bytes that are not UTF-8, in a chunk each. The first of them is 0xED.
            if chunk.invalid().first() == Some(&0xED) {
                text.push(char::REPLACEMENT_CHARACTER);
            }
        }
        Ok(Text(text))
    }
}

#[cfg(test)]
mod tests {
    use super::hook_context_of;

    #[test]
    fn reads_the_payload_and_nothing_else() {
        let line =
            r#"{"ts":1,"type":"session_start","hookContext":"{\"a\":\"\u00e9\"}","detail":null}"#;
        assert_eq!(hook_context_of(line).as_deref(), Some(r#"{"a":"é"}"#));
        for other in [
            r#"{"ts":1}"#,
            r#"{"hookContext":1}"#,
            r#"{"hookContext":null}"#,
            r#"{"hookContext":["a"]}"#,
            r#"["hookContext"]"#,
            r#""hookContext""#,
            "null",
            "",
            r#"{"hookContext":"cut"#,
            r#"{"hookContext":"a"} b"#,
            "{\"hookContext\":\"a\tb\"}",
            "{\"hookContext\":\"a\",\"detail\":\"a\tb\"}",
        ] {
            assert_eq!(hook_context_of(other), None, "{other}");
        }
    }

    #[test]
    fn reads_a_payload_that_was_cut_inside_an_emoji() {
        let line = r#"{"other":"\udc00","hookContext":"id \ud83d\ude42 \ud83d"}"#;
        assert_eq!(hook_context_of(line).as_deref(), Some("id 🙂 \u{FFFD}"));
    }
}
