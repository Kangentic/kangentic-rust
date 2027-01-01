//! What is told about a place in a text while the pointer rests on it.

use crate::ranges::Range;
use crate::view::pane::LONGEST_LINE;

/// `editor.maxTokenizationLineLength`
const LONGEST_COLORED: usize = 20_000;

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
}

/// What is told in a line that is too long to be shown whole or to be colored: `MarkdownHoverParticipant.computeSync`.
/// Its link changes a setting that the original's own editor never reads.
#[must_use]
pub fn long_line_message(length: usize, place: Range) -> Option<Message> {
    let (what, setting) = if length > LONGEST_LINE && place.start.column >= LONGEST_LINE {
        (
            "Rendering paused for long line",
            "editor.stopRenderingLineAfter",
        )
    } else if length >= LONGEST_COLORED {
        (
            "Tokenization is skipped for long lines",
            "editor.maxTokenizationLineLength",
        )
    } else {
        return None;
    };
    let words = vec![
        Word::Plain(format!(
            "{what} for performance reasons. This can be configured via "
        )),
        Word::Code(setting.to_owned()),
        Word::Plain(". ".to_owned()),
        Word::Link {
            text: "Don't Show Again",
            title: String::new(),
            url: "command:editor.action.hideLongLineWarningHover".to_owned(),
            href: String::new(),
        },
    ];
    Some(Message {
        range: place,
        words,
        copied: None,
        is_wider: false,
    })
}
