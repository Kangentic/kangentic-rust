//! Text as the originals hold it: patterns, and lengths in UTF-16 units.

use kangentic_shared_domain::js;
use regex::Regex;

/// A pattern of the original, which is a constant.
pub fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}

/// A text that grows by pieces and knows its length in UTF-16 units.
#[derive(Debug, Default)]
pub struct CountedText {
    text: String,
    units: usize,
}

impl CountedText {
    pub fn push(&mut self, piece: &str) {
        self.text.push_str(piece);
        self.units += js::length(piece);
    }

    pub const fn units(&self) -> usize {
        self.units
    }

    pub const fn as_str(&self) -> &str {
        self.text.as_str()
    }

    pub const fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Everything, which leaves this empty.
    pub fn take(&mut self) -> String {
        self.units = 0;
        std::mem::take(&mut self.text)
    }

    /// Up to `units` from the front. A character that does not fit whole stays.
    pub fn take_front(&mut self, units: usize) -> String {
        if self.units <= units {
            return self.take();
        }
        let front = js::first_units(&self.text, units).to_owned();
        self.text.drain(..front.len());
        self.units -= js::length(&front);
        front
    }
}

impl From<String> for CountedText {
    fn from(text: String) -> Self {
        Self {
            units: js::length(&text),
            text,
        }
    }
}
