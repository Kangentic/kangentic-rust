//! What a terminal on the screen does not answer when an agent asks what it can do.
//!
//! Only a terminal on the screen answers such a question, so an agent that behaves differently for an answer
//! would depend on whether anyone was looking when it started. `.claude/rules/xterm-query-replies.md` has the
//! measurements.

use serde::Serialize;

/// The terminal's optional extensions, each named so that no new default turns one on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VtExtensions {
    pub kitty_keyboard: bool,
    pub win32_input_mode: bool,
    /// Answers to a question about light or dark colors, and reports of a change.
    pub color_scheme_query: bool,
}

/// The extensions of every terminal whose input reaches a session.
pub const TERMINAL_VT_EXTENSIONS: VtExtensions = VtExtensions {
    kitty_keyboard: false,
    win32_input_mode: false,
    color_scheme_query: false,
};

/// Whether a CSI sequence is the question for the terminal's name and version (XTVERSION, `CSI > q`). A
/// terminal whose input reaches a session drops it and sends no answer. That has to hold before the first byte
/// is written, because recorded output asks the question again.
#[must_use]
pub fn is_xtversion_query(prefix: Option<char>, intermediates: &str, last: char) -> bool {
    prefix == Some('>') && intermediates.is_empty() && last == 'q'
}
