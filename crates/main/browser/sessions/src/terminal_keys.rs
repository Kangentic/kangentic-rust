//! A key the user pressed, as the bytes a terminal reads.
//!
//! In the original this carries letters typed during an agent's click from the page to the terminal. In a
//! WebView2 pane the app keeps the keyboard through a drive, so nothing calls it on Windows.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TerminalKey {
    /// The browser's name for the key: the letter itself, or a word such as `Enter`.
    pub key: String,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

/// `None` drops the key. A wrong sequence in a live shell is worse than a lost key, so everything that is
/// not certain is dropped, chords with Ctrl included.
#[must_use]
pub fn encode_terminal_key(input: &TerminalKey) -> Option<String> {
    if input.meta || input.control {
        return None;
    }
    let key = input.key.as_str();
    let is_one_unit = key.encode_utf16().count() == 1;
    if input.alt {
        return (is_one_unit && key.is_ascii()).then(|| format!("\u{1b}{key}"));
    }
    let sequence = match key {
        "Enter" => "\r",
        "Tab" => "\t",
        "Backspace" => "\u{7f}",
        "Escape" => "\u{1b}",
        "ArrowUp" => "\u{1b}[A",
        "ArrowDown" => "\u{1b}[B",
        "ArrowRight" => "\u{1b}[C",
        "ArrowLeft" => "\u{1b}[D",
        "Home" => "\u{1b}[H",
        "End" => "\u{1b}[F",
        "Delete" => "\u{1b}[3~",
        "PageUp" => "\u{1b}[5~",
        "PageDown" => "\u{1b}[6~",
        _ if is_one_unit => key,
        _ => return None,
    };
    Some(sequence.to_owned())
}
