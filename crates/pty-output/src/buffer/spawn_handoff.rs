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
static DESIGNATION_ESCAPE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b[\x20-\x2f]+[\x30-\x7e]"));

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

/// How much of a text [`has_printable_output`] looks at first.
const FIRST_LOOK_BYTES: usize = 4096;

/// Whether [`strip_ansi_sequences`] leaves anything.
#[must_use]
pub fn has_printable_output(text: &str) -> bool {
    leaves_anything(text, FIRST_LOOK_BYTES)
}

/// Looks at the start of the text first, and at more only while nothing is found.
///
/// Every code starts with an escape. So what is left of a start that ends right before one is left of the whole
/// text too.
fn leaves_anything(text: &str, first_look: usize) -> bool {
    let mut looked = first_look;
    while let Some(rest) = text.as_bytes().get(looked..) {
        let Some(escape) = rest.iter().position(|byte| *byte == b'\x1b') else {
            break;
        };
        let end = looked + escape;
        if !strip_ansi_sequences(&text[..end]).is_empty() {
            return true;
        }
        looked = (end + 1) * 8;
    }
    !strip_ansi_sequences(text).is_empty()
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

    use super::{leaves_anything, strip_ansi_sequences};

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        #[test]
        fn a_look_at_the_start_answers_as_the_whole_text_does(
            text in "(\u{1b}|\u{1b}\\[|\u{1b}\\]|\u{1b}\\\\|[\\[\\]\\\\PX(m3; a\u{7}\n😀é]){0,24}",
            first_look in 0_usize..12,
        ) {
            prop_assert_eq!(leaves_anything(&text, first_look), !strip_ansi_sequences(&text).is_empty());
        }
    }
}
