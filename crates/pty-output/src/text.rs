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

/// A text longer than this grows by an eighth, and no longer to twice what it has. The ring of a terminal grows to three
/// quarters of a megabyte and stays there, so doubling would leave it half empty for good.
const LARGE: usize = 256 * 1024;

/// A text that grows by pieces and knows its length in UTF-16 units.
#[derive(Debug, Default)]
pub struct CountedText {
    text: String,
    /// The bytes at the front of `text` that were taken. They go all at once, because each time moves the rest.
    taken: usize,
    /// Without the taken ones.
    units: usize,
}

impl CountedText {
    pub fn push(&mut self, piece: &str) {
        self.push_counted(piece, js::length(piece));
    }

    /// [`Self::push`] for a piece whose length is known.
    pub fn push_counted(&mut self, piece: &str, units: usize) {
        let needed = self.text.len() + piece.len();
        if needed > self.text.capacity() && needed > LARGE {
            self.text.reserve_exact(piece.len() + needed / 8);
        }
        self.text.push_str(piece);
        self.units += units;
    }

    pub const fn units(&self) -> usize {
        self.units
    }

    pub fn as_str(&self) -> &str {
        &self.text[self.taken..]
    }

    pub const fn is_empty(&self) -> bool {
        self.text.len() == self.taken
    }

    /// Everything, which leaves this empty.
    pub fn take(&mut self) -> String {
        self.units = 0;
        let mut text = std::mem::take(&mut self.text);
        text.drain(..std::mem::take(&mut self.taken));
        text
    }

    /// Up to `units` from the front. A character that does not fit whole stays.
    pub fn take_front(&mut self, units: usize) -> String {
        if self.units <= units {
            return self.take();
        }
        let front = js::first_units(self.as_str(), units).to_owned();
        self.taken += front.len();
        self.units -= js::length(&front);
        if self.taken > self.text.len() / 2 {
            self.text.drain(..std::mem::take(&mut self.taken));
        }
        front
    }

    /// Takes out the first `bytes`, which are `units` long.
    pub fn drop_front(&mut self, bytes: usize, units: usize) {
        self.text.drain(..std::mem::take(&mut self.taken) + bytes);
        self.units -= units;
    }
}

impl From<String> for CountedText {
    fn from(text: String) -> Self {
        Self {
            units: js::length(&text),
            text,
            taken: 0,
        }
    }
}
