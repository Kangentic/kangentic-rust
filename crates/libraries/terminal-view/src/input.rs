//! Keys, the mouse, pasted text and an input method's typing, as the bytes a program reads.

pub mod compose;
pub mod keys;
pub mod mouse;
pub mod move_cursor;
pub mod touch;

/// The system the page runs on. A few keys and clicks differ between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
    Linux,
}

/// The keys held down during a key press or a click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is its own key")]
pub struct Held {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub alt_graph: bool,
}

/// Pasted text as a program gets it. In bracketed paste mode it goes between two marks, and an escape
/// character in it is shown instead of sent, so the text cannot end the paste itself.
///
/// Follows `browser/Clipboard.ts` of xterm.js.
/// Copyright (c) 2016 The xterm.js authors. MIT License.
#[must_use]
pub fn paste(text: &str, bracketed: bool) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "\u{241b}"))
    } else {
        text
    }
}
