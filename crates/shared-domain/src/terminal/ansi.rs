//! Terminal output without its escape sequences, also when a chunk ends in the middle of one.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js;

/// The longest unfinished sequence that is kept for the next chunk, in UTF-16 units.
const MAX_CARRY_LENGTH: usize = 4096;

/// The escape sequence the text breaks off in, or an empty text.
#[must_use]
pub fn trailing_partial_escape(text: &str) -> &str {
    static PARTIAL: LazyLock<Regex> = LazyLock::new(|| {
        js::pattern(r"\x1b(?:\[[\x30-\x3f]*[\x20-\x2f]*|[\]P_^X][^\x07\x1b]*\x1b?|[\x20-\x2f]+)?$")
    });
    PARTIAL.find(text).map_or("", |partial| partial.as_str())
}

/// What to put before the next chunk for a [`trailing_partial_escape`]. Of one that is too long, only the
/// start stays, so its rest still reads as a sequence, and an ESC at the end, which may begin its end.
#[must_use]
pub fn carry_for_partial_escape(partial: &str) -> String {
    if js::length(partial) <= MAX_CARRY_LENGTH {
        return partial.to_owned();
    }
    let end = if partial.ends_with('\x1b') { "\x1b" } else { "" };
    format!("{}{end}", js::first_units(partial, 2))
}

/// Where the output begins in a text that was cut inside a title or a link, in bytes. 0 when it was not.
#[must_use]
pub fn skip_truncated_string_sequence(data: &str) -> usize {
    let mut units = 0;
    for (index, character) in data.char_indices() {
        match character {
            _ if units >= MAX_CARRY_LENGTH => return 0,
            '\x07' => return index + 1,
            '\x1b' if data[index + 1..].starts_with('\\') => return index + 2,
            '\0'..' ' => return 0,
            _ => units += character.len_utf16(),
        }
    }
    0
}

/// Takes the links out of a terminal's output and leaves their labels. A sequence may be cut anywhere
/// between two chunks.
#[derive(Debug, Default, Clone)]
pub struct HyperlinkStripper {
    carry: String,
}

impl HyperlinkStripper {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The chunk without its links. What may be the start of one waits for the next chunk.
    pub fn strip(&mut self, chunk: &str) -> String {
        static PARTIAL: LazyLock<Regex> =
            LazyLock::new(|| js::pattern(r"\x1b(?:\](?:8(?:;[^\x07\x1b]*\x1b?)?)?)?$"));
        static SEQUENCE: LazyLock<Regex> =
            LazyLock::new(|| js::pattern(r"\x1b\]8;[^\x07\x1b]*(?:\x07|\x1b\\)"));

        if self.carry.is_empty()
            && !chunk.contains("\x1b]8")
            && !chunk.ends_with('\x1b')
            && !chunk.ends_with("\x1b]")
        {
            return chunk.to_owned();
        }
        let mut text = std::mem::take(&mut self.carry) + chunk;
        let partial = PARTIAL.find(&text).map_or(text.len(), |partial| partial.start());
        if js::length(&text[partial..]) <= MAX_CARRY_LENGTH {
            self.carry = text.split_off(partial);
        }
        SEQUENCE.replace_all(&text, "").into_owned()
    }
}

/// Puts each link's address before its label, for a text that then loses its sequences.
#[must_use]
pub fn expose_hyperlink_targets(text: &str) -> String {
    static OPEN: LazyLock<Regex> =
        LazyLock::new(|| js::pattern(r"\x1b\]8;[^;\x07\x1b]*;([^\x07\x1b]+)(?:\x07|\x1b\\)"));
    OPEN.replace_all(text, "${1} ").into_owned()
}

/// Takes out every escape sequence and control character but tabs and line ends. The spaces before a line end
/// stay.
#[must_use]
pub fn strip_ansi_control_codes(text: &str) -> String {
    /// In this order: titles, links and other strings, then colors and moves, then short sequences, then
    /// what is left of them.
    static CODES: LazyLock<[Regex; 5]> = LazyLock::new(|| {
        [
            r"(?s)(?:\x1b[P\]X^_]|\x90|\x9d|\x9e|\x9f|\x98).*?(?:\x1b\\|\x07|\x9c)",
            r"(?:\x1b\[|\x9b)[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]",
            r"\x1b[\x20-\x7e]",
            r"[\x80-\x9f]",
            r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]",
        ]
        .map(js::pattern)
    });
    let mut text = Cow::Borrowed(text);
    for codes in CODES.iter() {
        // Most text has none of them, and is not copied again for each.
        let stripped = match codes.replace_all(&text, "") {
            Cow::Owned(stripped) => stripped,
            Cow::Borrowed(_) => continue,
        };
        text = Cow::Owned(stripped);
    }
    text.into_owned()
}

/// The text a person reads: no sequences, `\n` line ends, at most one empty line in a row, and no spaces at
/// the end of a line. The original also calls it `sanitizeTranscriptText`.
#[must_use]
pub fn strip_ansi_escapes(text: &str) -> String {
    static EMPTY_LINES: LazyLock<Regex> = LazyLock::new(|| js::pattern(r"\n{3,}"));
    // JavaScript also ends a line at U+2028 and U+2029.
    static LINE_END_SPACES: LazyLock<Regex> =
        LazyLock::new(|| js::pattern(r"[ \t]+([\n\x{2028}\x{2029}]|$)"));
    let lines = strip_ansi_control_codes(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines = EMPTY_LINES.replace_all(&lines, "\n\n");
    LINE_END_SPACES.replace_all(&lines, "${1}").into_owned()
}

/// [`strip_ansi_escapes`] for a screen Windows drew, which moves the cursor in place of writing spaces and
/// line ends.
#[must_use]
pub fn readable_terminal_text(text: &str) -> String {
    const MAX_EXPANDED_SPACES: usize = 256;
    static MOVE_RIGHT: LazyLock<Regex> = LazyLock::new(|| js::pattern(r"\x1b\[([0-9]*)C"));
    static MOVE_TO_LINE: LazyLock<Regex> = LazyLock::new(|| js::pattern(r"\x1b\[(?:[0-9]*;1)?H"));
    let spaced = MOVE_RIGHT.replace_all(text, |found: &Captures| {
        let columns = match &found[1] {
            "" => 1,
            // Only a number too large for `usize` fails.
            digits => digits.parse().unwrap_or(MAX_EXPANDED_SPACES),
        };
        " ".repeat(columns.min(MAX_EXPANDED_SPACES))
    });
    strip_ansi_escapes(&MOVE_TO_LINE.replace_all(&spaced, "\n"))
}
