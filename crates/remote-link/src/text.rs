//! Small text rules of JavaScript that several parts need.

use std::cmp::Ordering;

/// `text.length`
#[must_use]
pub(crate) fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `text.slice(0, units)`, without the half an emoji a cut can leave at the end.
#[must_use]
pub(crate) fn first_units(text: &str, units: usize) -> &str {
    let mut taken = 0;
    let end = text.char_indices().find(|(_, character)| {
        taken += character.len_utf16();
        taken > units
    });
    end.map_or(text, |(index, _)| &text[..index])
}

/// `left < right` for two texts, which compares their UTF-16 units.
#[must_use]
pub(crate) fn compare_units(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

/// Text that arrives in pieces: a character cut by the edge of a piece is held until the rest of it comes.
#[derive(Debug, Default)]
pub(crate) struct TextPieces {
    held: Vec<u8>,
}

impl TextPieces {
    /// The text that is whole now. Bytes that are not UTF-8 become U+FFFD.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        self.held.extend_from_slice(bytes);
        let mut text = String::new();
        let mut rest = self.held.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(whole) => {
                    text.push_str(whole);
                    rest = &[];
                    break;
                }
                Err(error) => {
                    let (whole, after) = rest.split_at(error.valid_up_to());
                    text.push_str(&String::from_utf8_lossy(whole));
                    let Some(wrong) = error.error_len() else {
                        rest = after;
                        break;
                    };
                    text.push('\u{FFFD}');
                    rest = &after[wrong..];
                }
            }
        }
        self.held = rest.to_vec();
        text
    }

    /// The stream ended: half a character that never got its rest is U+FFFD.
    pub(crate) fn end(&mut self) -> &'static str {
        if std::mem::take(&mut self.held).is_empty() {
            ""
        } else {
            "\u{FFFD}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_character_whole_across_pieces() {
        let text = "a\u{e9}\u{1F600}\u{754c}b";
        for size in 1..text.len() {
            let mut pieces = TextPieces::default();
            let joined: String = text
                .as_bytes()
                .chunks(size)
                .map(|piece| pieces.push(piece))
                .collect();
            assert_eq!((joined.as_str(), pieces.end()), (text, ""), "{size}");
        }
    }

    #[test]
    fn replaces_what_is_no_character() {
        let mut pieces = TextPieces::default();
        assert_eq!(pieces.push(b"a\xFFb\xE2\x82"), "a\u{FFFD}b");
        assert_eq!(pieces.push(b"x"), "\u{FFFD}x");
        assert_eq!(pieces.push(b"\xF0\x9F"), "");
        assert_eq!(pieces.end(), "\u{FFFD}");
        assert_eq!(pieces.end(), "");
    }

    #[test]
    fn cuts_by_utf16_units() {
        let text = "ab\u{1F600}cd";
        assert_eq!(units(text), 6);
        assert_eq!(first_units(text, 3), "ab");
        assert_eq!(first_units(text, 4), "ab\u{1F600}");
        assert_eq!(first_units(text, 9), text);
        assert_eq!(compare_units("\u{FFFD}", "\u{1F600}"), Ordering::Greater);
    }
}
