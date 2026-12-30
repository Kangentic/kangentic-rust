//! A terminal nobody sees, which plays a recording at the size it was recorded at.
//!
//! The bytes of a recording fit only the grid they were recorded on. On any other grid the demo writes them into this
//! terminal, and draws what it shows into the visitor's own, fitted to that one (`demo/README.md`, "Live replay").

mod rows;
#[cfg(target_family = "wasm")]
mod web;

use kangentic_terminal_view::model::{Options, Terminal};

use rows::physical_rows;
#[cfg(target_family = "wasm")]
pub use web::loader;

/// The rows kept above the screen, as the visitor's own terminal keeps them.
const HISTORY: usize = 5000;

/// A session's start comes as one text of up to 4 million letters. The page's memory never shrinks again, so it takes
/// this many at a time.
#[cfg(any(test, target_family = "wasm"))]
const PART: u32 = 64 * 1024;

const SHOW_CURSOR: &str = "\x1b[?25h";
const HIDE_CURSOR: &str = "\x1b[?25l";
const CLEAR_HISTORY: &str = "\x1b[3J";

/// What the terminal shows at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayFrame {
    /// The screen and some rows above it, each a row of its own.
    pub frame: String,
    /// Whether the agent hid its cursor. The rows do not say it.
    pub cursor_hidden: bool,
    /// How many rows went above the screen so far.
    pub scrolled_rows: usize,
    pub alternate: bool,
    /// Whether the agent cleared the rows above its screen since the last frame.
    pub history_cleared: bool,
}

pub struct ReplayTerminal {
    terminal: Terminal,
    cursor_hidden: bool,
    history_cleared: bool,
}

impl ReplayTerminal {
    #[must_use]
    pub fn new(columns: usize, rows: usize) -> Self {
        let options = Options {
            scrollback: HISTORY,
            ..Options::default()
        };
        Self {
            terminal: Terminal::new(columns, rows, options),
            cursor_hidden: false,
            history_cleared: false,
        }
    }

    /// Takes the next part of the recording. No escape code may go on in the next call but one that the recording itself
    /// cut, because the two codes looked for here are looked for in each part.
    pub fn write(&mut self, text: &str) {
        let (shown, hidden) = (text.rfind(SHOW_CURSOR), text.rfind(HIDE_CURSOR));
        if shown != hidden {
            self.cursor_hidden = hidden > shown;
        }
        self.history_cleared |= text.contains(CLEAR_HISTORY);
        self.terminal.write(text);
        // Nobody draws this terminal or answers its program, so what a write leaves for them would only pile up.
        self.terminal.take_events();
        self.terminal.take_activity();
        self.terminal.take_dirty();
    }

    pub fn frame(&mut self, rows_above: usize) -> ReplayFrame {
        let content = self.terminal.content();
        ReplayFrame {
            frame: physical_rows(content, rows_above),
            cursor_hidden: self.cursor_hidden,
            scrolled_rows: usize::try_from(content.normal_buffer().base).unwrap_or(0),
            alternate: content.is_alternate(),
            history_cleared: std::mem::take(&mut self.history_cleared),
        }
    }
}

/// Where a part of a long text ends: ahead of an escape code, so that none is cut in two, or else between two letters. The
/// text is JavaScript's. `last_escape` finds the last escape sign at a place or before it, and `unit` gives what is at one.
#[cfg(any(test, target_family = "wasm"))]
fn part_end(
    length: u32,
    start: u32,
    last_escape: impl Fn(u32) -> Option<u32>,
    unit: impl Fn(u32) -> u32,
) -> u32 {
    let end = start + PART;
    if end >= length {
        return length;
    }
    if let Some(code) = last_escape(end).filter(|code| *code > start) {
        return code;
    }
    // The second half of a letter that JavaScript has as two.
    let is_half = (0xDC00..0xE000).contains(&unit(end));
    if is_half { end - 1 } else { end }
}

#[cfg(test)]
mod tests;
