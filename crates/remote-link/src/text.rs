//! Text that arrives in pieces.

use kangentic_shared_domain::js::{last_units, trim};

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

/// The end of what a program complained about, which says why it ended.
pub(crate) struct Complaints {
    pieces: TextPieces,
    tail: String,
    /// In UTF-16 units.
    limit: usize,
}

impl Complaints {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            pieces: TextPieces::default(),
            tail: String::new(),
            limit,
        }
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        let text = self.pieces.push(bytes);
        self.add(&text);
    }

    fn add(&mut self, text: &str) {
        self.tail.push_str(text);
        self.tail = last_units(&self.tail, self.limit).to_owned();
    }

    /// All of it, or `None` when the program said nothing.
    pub(crate) fn end(mut self) -> Option<String> {
        let rest = self.pieces.end();
        self.add(rest);
        Some(trim(&self.tail).to_owned()).filter(|said| !said.is_empty())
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
}
