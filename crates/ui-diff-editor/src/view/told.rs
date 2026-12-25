//! What is told about a place in a text while the pointer rests on it.

use crate::ranges::Range;

/// A piece of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
    Plain(String),
    /// In the font of code.
    Code(String),
    Link {
        text: &'static str,
        title: String,
        /// Where a click leads.
        url: String,
        /// What the browser may know of it. Empty when it is not for the browser.
        href: String,
    },
}

/// One message. Several can be told of one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// What it is about, within one line.
    pub range: Range,
    pub words: Vec<Word>,
    /// What its button copies, or none for the words as they are seen.
    pub copied: Option<String>,
    /// Whether it is told one character further on each side too: `showIfCollapsed`.
    pub is_wider: bool,
}

impl Message {
    /// Whether it is told where the pointer rests on this: `ContentHoverComputer._getLineDecorations`.
    #[must_use]
    pub fn is_about(&self, place: Range) -> bool {
        let more = usize::from(self.is_wider);
        self.range.start.line == place.start.line
            && self.range.start.column <= place.start.column + more
            && place.end.column <= self.range.end.column + more
    }

    /// Whether it stays when the pointer goes on to this: `isValidForHoverAnchor`.
    #[must_use]
    pub fn stays_for(&self, place: Range) -> bool {
        self.range.start.column <= place.start.column && place.end.column <= self.range.end.column
    }
}
