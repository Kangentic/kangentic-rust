//! Where a new terminal's shell ends and the agent it started begins, which is the clear the shell writes in
//! between.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::text::pattern;

static BLANK_ROW_RUN: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?:\x1b\[K\r\n){3,}"));

/// `CSI 2 J`, `CSI 3 J`, or the blank repaint Windows writes for either: three or more erased rows, one
/// more erase, and the cursor sent home.
///
/// The original also refuses a run that starts in the middle of a longer one, so that its search stays
/// fast. The leftmost match is never one of those, so this finds the same places.
static SPAWN_HANDOFF_CLEAR: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\x1b\[[23]J|(?:\x1b\[K\r\n){3,}\x1b\[K\x1b\[H"));

/// A character set choice, such as `ESC ( B`.
static DESIGNATION_ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\x1b[\x20-\x2f]+[\x30-\x7e]"));

static STRING_SEQUENCE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\x1b[\]P_^X][^\x07\x1b]*(?:\x07|\x1b\\)?"));
static CONTROL_SEQUENCE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\x1b\[[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]"));
static CUT_CONTROL_SEQUENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b\[[\x20-\x3f]*$"));
static OTHER_ESCAPE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)\x1b(.)"));

/// Takes the character set choices out. [`strip_ansi_sequences`] would leave their last letter behind.
#[must_use]
pub fn strip_designation_escapes(text: &str) -> Cow<'_, str> {
    DESIGNATION_ESCAPE.replace_all(text, "")
}

/// What is left of `text` without escape codes and control characters.
#[must_use]
pub fn strip_ansi_sequences(text: &str) -> String {
    let text = STRING_SEQUENCE.replace_all(text, "");
    let text = CONTROL_SEQUENCE.replace_all(&text, "");
    let text = CUT_CONTROL_SEQUENCE.replace(&text, "");
    // JavaScript takes one UTF-16 unit after the escape, which leaves the second half of an emoji.
    let text = OTHER_ESCAPE.replace_all(
        &text,
        |found: &Captures<'_>| {
            if found[1].len() > 3 { "\u{FFFD}" } else { "" }
        },
    );
    text.replace(|character| character <= '\x1f', "")
}

/// Whether [`strip_ansi_sequences`] leaves anything.
#[must_use]
pub fn has_printable_output(text: &str) -> bool {
    prints_after_whole_codes(text) || !strip_ansi_sequences(text).is_empty()
}

/// Whether a character is printed with nothing but whole codes before it. No pass of [`strip_ansi_sequences`]
/// reaches such a character. After a code that is cut or holds another one a pass can join what it left, so there
/// this gives up.
fn prints_after_whole_codes(text: &str) -> bool {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|character| character <= '\x1f' && character != '\x1b');
        let Some(code) = rest.strip_prefix('\x1b') else {
            return !rest.is_empty();
        };
        let after = match code.chars().next() {
            None | Some('\x1b') => None,
            Some('[') => after_control_sequence(&code[1..]),
            Some(']' | 'P' | '_' | '^' | 'X') => Some(after_string_sequence(&code[1..])),
            Some(other) => Some(&code[other.len_utf8()..]),
        };
        let Some(after) = after else {
            return false;
        };
        rest = after;
    }
}

/// What follows the end of [`CONTROL_SEQUENCE`], or `None` when it has none.
fn after_control_sequence(code: &str) -> Option<&str> {
    let code = code.trim_start_matches(|character| matches!(character, '\x30'..='\x3f'));
    let code = code.trim_start_matches(|character| matches!(character, '\x20'..='\x2f'));
    code.strip_prefix(|character| matches!(character, '\x40'..='\x7e'))
}

/// What follows [`STRING_SEQUENCE`], which also ends where another code starts.
fn after_string_sequence(code: &str) -> &str {
    let end = code.trim_start_matches(|character| !matches!(character, '\x07' | '\x1b'));
    end.strip_prefix('\x07')
        .or_else(|| end.strip_prefix("\x1b\\"))
        .unwrap_or(end)
}

/// The bytes of the clear that ends the shell's part: the first one with something printed before it, in
/// `text` or, when `printable_seen`, earlier.
#[must_use]
pub fn find_spawn_handoff_clear(text: &str, printable_seen: bool) -> Option<Range<usize>> {
    SPAWN_HANDOFF_CLEAR
        .find_iter(text)
        .find(|clear| printable_seen || has_printable_output(&text[..clear.start()]))
        .map(|clear| clear.range())
}

/// Which clear a launch's output shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpawnClearShape {
    /// `CSI 2 J`
    Ed2,
    /// `CSI 3 J`
    Ed3,
    /// Windows' blank rows with the cursor sent home.
    BlankRepaint,
    /// Blank rows after something was printed, and no cursor sent home.
    RowErases,
    None,
}

impl SpawnClearShape {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ed2 => "ed2",
            Self::Ed3 => "ed3",
            Self::BlankRepaint => "blank_repaint",
            Self::RowErases => "row_erases",
            Self::None => "none",
        }
    }
}

#[must_use]
pub fn spawn_clear_shape_of(text: &str) -> SpawnClearShape {
    if let Some(clear) = find_spawn_handoff_clear(text, false) {
        return match &text[clear] {
            "\x1b[2J" => SpawnClearShape::Ed2,
            "\x1b[3J" => SpawnClearShape::Ed3,
            _ => SpawnClearShape::BlankRepaint,
        };
    }
    let has_row_erases = BLANK_ROW_RUN
        .find_iter(text)
        .any(|run| has_printable_output(&text[..run.start()]));
    if has_row_erases {
        SpawnClearShape::RowErases
    } else {
        SpawnClearShape::None
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{has_printable_output, prints_after_whole_codes, strip_ansi_sequences};

    proptest! {
        // It took 7,000 texts to find what an earlier way got wrong.
        #![proptest_config(ProptestConfig::with_cases(40_000))]

        #[test]
        fn a_character_after_whole_codes_is_left(
            text in "(\u{1b}|\u{1b}\\[|\u{1b}\\]|\u{1b}\\\\|[\\[\\]\\\\PX(m3; a\u{7}\n😀é]){0,24}",
        ) {
            if prints_after_whole_codes(&text) {
                prop_assert!(!strip_ansi_sequences(&text).is_empty());
            }
        }
    }

    #[test]
    fn whole_codes_are_passed_without_the_patterns() {
        for text in [
            "a",
            "\x1b[?25l\x1b]0;title\x07\r\nC:",
            "\x1b]8;;cut\x1b[mx",
            "\x1b(B",
            "\x1b_a\x1b\\\x1b=é",
        ] {
            assert!(prints_after_whole_codes(text), "{text:?}");
        }
        for text in [
            "",
            "\x1b[2J\x1b[H\r\n",
            "\x1b]0;title\x07",
            "\x1b",
            "\x1b[1;2",
        ] {
            assert!(!has_printable_output(text), "{text:?}");
        }
    }
}
