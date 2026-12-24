//! The switches a terminal's program turned on, read from its output.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::text::pattern;

/// Switches a replay turns on again: cursor keys, mouse reports, focus reports and bracketed paste.
const RESTORABLE: [u32; 9] = [1, 1000, 1002, 1003, 1004, 1006, 1015, 1016, 2004];
const ALT_SCREEN: [u32; 3] = [47, 1047, 1049];
const BRACKETED_PASTE: u32 = 2004;
const SYNCHRONIZED_OUTPUT: u32 = 2026;
/// The longest unfinished switch kept for the next output.
const MAX_CARRY: usize = 64;

/// A switch, a full reset (`ESC c`), or a soft one (`CSI ! p`).
static SWITCHES: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b\[\?([0-9;]+)([hl])|\x1bc|\x1b\[!p"));

static CUT_SWITCH: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\x1b(?:\[[0-9?;]*!?)?$"));

#[derive(Debug, Default)]
pub(super) struct Modes {
    restorable: BTreeSet<u32>,
    pub in_alt_screen: bool,
    /// The program is in the middle of a frame it asked to be shown whole.
    pub synchronized_open: bool,
}

impl Modes {
    pub(super) fn read(&mut self, text: &str) {
        for found in SWITCHES.captures_iter(text) {
            let (Some(numbers), Some(action)) = (found.get(1), found.get(2)) else {
                self.restorable.clear();
                self.synchronized_open = false;
                // A soft reset stays on the alternate screen.
                if &found[0] == "\x1bc" {
                    self.in_alt_screen = false;
                }
                continue;
            };
            let is_on = action.as_str() == "h";
            for number in numbers
                .as_str()
                .split(';')
                .filter_map(|number| number.parse().ok())
            {
                self.switch(number, is_on);
            }
        }
    }

    fn switch(&mut self, number: u32, is_on: bool) {
        if RESTORABLE.contains(&number) {
            if is_on {
                self.restorable.insert(number);
            } else {
                self.restorable.remove(&number);
            }
        }
        if ALT_SCREEN.contains(&number) {
            self.in_alt_screen = is_on;
        }
        if number == SYNCHRONIZED_OUTPUT {
            self.synchronized_open = is_on;
        }
    }

    pub(super) fn has_bracketed_paste(&self) -> bool {
        self.restorable.contains(&BRACKETED_PASTE)
    }

    /// The code that turns the restorable switches on again.
    pub(super) fn restore(&self) -> String {
        if self.restorable.is_empty() {
            return String::new();
        }
        let numbers: Vec<String> = self.restorable.iter().map(u32::to_string).collect();
        format!("\x1b[?{}h", numbers.join(";"))
    }
}

/// The start of a switch that `text` breaks off in, or an empty text.
pub(super) fn cut_switch(text: &str) -> &str {
    text.rfind('\x1b')
        .map(|start| &text[start..])
        .filter(|rest| rest.len() <= MAX_CARRY && CUT_SWITCH.is_match(rest))
        .unwrap_or("")
}
