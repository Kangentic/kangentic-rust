//! Terminal output without its escape sequences, also when a chunk ends in the middle of one.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::codes::{Lines, plain_parts};
use crate::js;

/// The longest unfinished sequence that is kept for the next chunk, in UTF-16 units.
const MAX_CARRY_LENGTH: usize = 4096;

/// The escape sequence the text breaks off in, or an empty text.
#[must_use]
pub fn trailing_partial_escape(text: &str) -> &str {
    let Some(last) = text.rfind('\x1b') else {
        return "";
    };
    let body = &text[last + 1..];
    if body.is_empty() {
        // It may begin the end of a title or a link, which then breaks off too.
        let string = text[..last].rfind('\x1b').map(|start| &text[start..]);
        let is_open = |string: &&str| is_open_string(&string[1..string.len() - 1]);
        return string.filter(is_open).unwrap_or(&text[last..]);
    }
    let is_partial = match body.strip_prefix('[') {
        Some(rest) => rest
            .trim_start_matches(|character| matches!(character, '\x30'..='\x3f'))
            .trim_start_matches(is_intermediate)
            .is_empty(),
        None => is_open_string(body) || body.trim_start_matches(is_intermediate).is_empty(),
    };
    if is_partial { &text[last..] } else { "" }
}

const fn is_intermediate(character: char) -> bool {
    matches!(character, '\x20'..='\x2f')
}

/// Whether what follows an ESC begins a title, a link or another string, and does not end it.
fn is_open_string(body: &str) -> bool {
    body.starts_with([']', 'P', '_', '^', 'X']) && !body.contains('\x07')
}

/// What to put before the next chunk for a [`trailing_partial_escape`]. Of one that is too long, only the
/// start stays, so its rest still reads as a sequence, and an ESC at the end, which may begin its end.
#[must_use]
pub fn carry_for_partial_escape(partial: &str) -> String {
    if js::length(partial) <= MAX_CARRY_LENGTH {
        return partial.to_owned();
    }
    let end = if partial.ends_with('\x1b') {
        "\x1b"
    } else {
        ""
    };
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
        if self.carry.is_empty()
            && !chunk.contains("\x1b]8")
            && !chunk.ends_with('\x1b')
            && !chunk.ends_with("\x1b]")
        {
            return chunk.to_owned();
        }
        let text = match std::mem::take(&mut self.carry) {
            carry if carry.is_empty() => Cow::Borrowed(chunk),
            carry => Cow::Owned(carry + chunk),
        };
        let (whole, partial) = text.split_at(text.len() - trailing_partial_link(&text).len());
        if js::length(partial) <= MAX_CARRY_LENGTH {
            partial.clone_into(&mut self.carry);
            without_links(whole)
        } else {
            without_links(&text)
        }
    }
}

/// The link sequence the text breaks off in, or an empty text.
fn trailing_partial_link(text: &str) -> &str {
    let Some(last) = text.rfind('\x1b') else {
        return "";
    };
    let is_open_link = |body: &str| body.starts_with("]8;") && !body.contains('\x07');
    let body = &text[last + 1..];
    if body.is_empty() {
        let link = text[..last].rfind('\x1b').map(|start| &text[start..]);
        let is_open = |link: &&str| is_open_link(&link[1..link.len() - 1]);
        return link.filter(is_open).unwrap_or(&text[last..]);
    }
    if matches!(body, "]" | "]8") || is_open_link(body) {
        &text[last..]
    } else {
        ""
    }
}

fn without_links(text: &str) -> String {
    const START: &str = "\x1b]8;";
    let mut labels = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(START) {
        let address = &rest[start + START.len()..];
        let after = address.find(['\x07', '\x1b']).and_then(|end| {
            let end = &address[end..];
            end.strip_prefix('\x07')
                .or_else(|| end.strip_prefix("\x1b\\"))
        });
        // One without an end stays. The next one starts after it.
        let kept = if after.is_some() {
            start
        } else {
            start + START.len()
        };
        labels.push_str(&rest[..kept]);
        rest = after.unwrap_or(address);
    }
    labels.push_str(rest);
    labels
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
    let mut plain = String::with_capacity(text.len());
    if plain_parts(text, |part| plain.push_str(part)) {
        return plain;
    }
    strip_with_patterns(text)
}

/// The patterns of the original, for a text where taking a code out can make a new one.
fn strip_with_patterns(text: &str) -> String {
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
    let mut lines = Lines::with_capacity(text.len());
    if !plain_parts(text, |part| lines.push(part)) {
        lines = Lines::default();
        lines.push(&strip_with_patterns(text));
    }
    lines.finish()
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// The patterns the original has for the rest of this file.
    struct Original {
        empty_lines: Regex,
        line_end_spaces: Regex,
        partial_escape: Regex,
        partial_link: Regex,
        link: Regex,
    }

    static ORIGINAL: LazyLock<Original> = LazyLock::new(|| Original {
        empty_lines: js::pattern(r"\n{3,}"),
        line_end_spaces: js::pattern(r"[ \t]+([\n\x{2028}\x{2029}]|$)"),
        partial_escape: js::pattern(
            r"\x1b(?:\[[\x30-\x3f]*[\x20-\x2f]*|[\]P_^X][^\x07\x1b]*\x1b?|[\x20-\x2f]+)?$",
        ),
        partial_link: js::pattern(r"\x1b(?:\](?:8(?:;[^\x07\x1b]*\x1b?)?)?)?$"),
        link: js::pattern(r"\x1b\]8;[^\x07\x1b]*(?:\x07|\x1b\\)"),
    });

    fn strip_as_the_original(text: &str) -> String {
        let lines = strip_with_patterns(text)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let lines = ORIGINAL.empty_lines.replace_all(&lines, "\n\n");
        ORIGINAL
            .line_end_spaces
            .replace_all(&lines, "${1}")
            .into_owned()
    }

    fn first<'text>(pattern: &Regex, text: &'text str) -> &'text str {
        pattern.find(text).map_or("", |found| found.as_str())
    }

    const PIECES: [&str; 40] = [
        "\x1b",
        "\x1b[",
        "\x1b]",
        "\x1b]8;",
        "\x1bP",
        "\x1b\\",
        "\x1b(B",
        "\x1b[0m",
        "\x1b[?25l",
        "\x1b[1;3",
        "\x1b[ q",
        "[",
        "]",
        "8",
        ";",
        "m",
        "\\",
        "B",
        "\x07",
        "\0",
        "\x7f",
        "\u{9c}",
        "\u{9b}",
        "\u{9d}",
        "\u{a0}",
        "\u{2028}",
        "\u{2029}",
        "\u{2026}",
        "é",
        "🚀",
        " ",
        " ",
        "\t",
        "\n",
        "\n",
        "\r",
        "\r\n",
        "a",
        "text",
        "~",
    ];

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The one pass finds what the patterns find, also where codes break off or join.
        #[test]
        fn one_pass_strips_what_the_patterns_strip(pieces in prop::collection::vec(prop::sample::select(&PIECES[..]), 0..14)) {
            let text = pieces.concat();
            prop_assert_eq!(strip_ansi_control_codes(&text), strip_with_patterns(&text));
            prop_assert_eq!(strip_ansi_escapes(&text), strip_as_the_original(&text));
            prop_assert_eq!(trailing_partial_escape(&text), first(&ORIGINAL.partial_escape, &text));
            prop_assert_eq!(trailing_partial_link(&text), first(&ORIGINAL.partial_link, &text));
            prop_assert_eq!(without_links(&text), ORIGINAL.link.replace_all(&text, "").into_owned());
        }
    }
}
