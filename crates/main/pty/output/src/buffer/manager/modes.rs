//! The switches a terminal's program turned on, read from its output.

use std::collections::BTreeSet;

/// Switches a replay turns on again: cursor keys, mouse reports, focus reports and bracketed paste.
const RESTORABLE: [u32; 9] = [1, 1000, 1002, 1003, 1004, 1006, 1015, 1016, 2004];
const ALT_SCREEN: [u32; 3] = [47, 1047, 1049];
const BRACKETED_PASTE: u32 = 2004;
const SYNCHRONIZED_OUTPUT: u32 = 2026;
/// The longest unfinished switch kept for the next output.
const MAX_CARRY: usize = 64;

#[derive(Debug, Default)]
pub(super) struct Modes {
    restorable: BTreeSet<u32>,
    pub in_alt_screen: bool,
    /// The program is in the middle of a frame it asked to be shown whole.
    pub synchronized_open: bool,
}

impl Modes {
    pub(super) fn read(&mut self, text: &str) {
        let mut rest = text;
        while let Some(start) = rest.find('\x1b') {
            rest = &rest[start + 1..];
            if let Some(code) = rest.strip_prefix("[?") {
                self.read_switch(code);
            } else if rest.starts_with('c') || rest.starts_with("[!p") {
                self.restorable.clear();
                self.synchronized_open = false;
                // A soft reset stays on the alternate screen.
                if rest.starts_with('c') {
                    self.in_alt_screen = false;
                }
            }
        }
    }

    /// Reads `1;1006h`, when `code` starts with that.
    fn read_switch(&mut self, code: &str) {
        let is_number = |byte: u8| byte.is_ascii_digit() || byte == b';';
        let Some(end) = code
            .bytes()
            .position(|byte| !is_number(byte))
            .filter(|end| *end > 0)
        else {
            return;
        };
        let is_on = match code.as_bytes()[end] {
            b'h' => true,
            b'l' => false,
            _ => return,
        };
        for number in code[..end]
            .split(';')
            .filter_map(|number| number.parse().ok())
        {
            self.switch(number, is_on);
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
    let is_cut = |rest: &&str| {
        let code = &rest[1..];
        let is_parameter =
            |character: char| character.is_ascii_digit() || matches!(character, '?' | ';');
        let after = code
            .strip_prefix('[')
            .map(|code| code.trim_start_matches(is_parameter));
        rest.len() <= MAX_CARRY && (code.is_empty() || matches!(after, Some("" | "!")))
    };
    let last = text.rfind('\x1b').map(|start| &text[start..]);
    last.filter(is_cut).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use proptest::prelude::*;
    use regex::Regex;

    use super::*;
    use crate::text::pattern;

    /// The patterns of the original.
    static SWITCHES: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\x1b\[\?([0-9;]+)([hl])|\x1bc|\x1b\[!p"));
    static CUT_SWITCH: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\x1b(?:\[[0-9?;]*!?)?$"));

    fn read_by_pattern(text: &str) -> Modes {
        let mut modes = Modes::default();
        for found in SWITCHES.captures_iter(text) {
            if let (Some(numbers), Some(action)) = (found.get(1), found.get(2)) {
                let numbers = numbers
                    .as_str()
                    .split(';')
                    .filter_map(|number| number.parse().ok());
                numbers.for_each(|number| modes.switch(number, action.as_str() == "h"));
                continue;
            }
            modes.restorable.clear();
            modes.synchronized_open = false;
            modes.in_alt_screen &= &found[0] != "\x1bc";
        }
        modes
    }

    fn output() -> impl Strategy<Value = String> {
        let pieces = [
            "\x1b",
            "\x1b[?",
            "\x1b[!p",
            "\x1bc",
            "[",
            "?",
            ";",
            "!",
            "p",
            "c",
            "h",
            "l",
            "1",
            "47",
            "1049",
            "2004",
            "2026",
            "99999999999",
            "é",
        ];
        prop::collection::vec(prop::sample::select(pieces.to_vec()), 0..16)
            .prop_map(|pieces| pieces.concat())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(5_000))]

        #[test]
        fn reads_switches_as_the_pattern_does(text in output()) {
            let mut modes = Modes::default();
            modes.read(&text);
            let expected = read_by_pattern(&text);
            prop_assert_eq!(modes.restorable, expected.restorable);
            prop_assert_eq!(modes.in_alt_screen, expected.in_alt_screen);
            prop_assert_eq!(modes.synchronized_open, expected.synchronized_open);
        }

        #[test]
        fn finds_a_cut_switch_as_the_pattern_does(text in output(), numbers in "[0-9;]{0,70}") {
            for text in [format!("{text}{numbers}"), format!("{text}\x1b[?{numbers}")] {
                let last = text.rfind('\x1b').map(|start| &text[start..]);
                let expected = last.filter(|rest| rest.len() <= MAX_CARRY && CUT_SWITCH.is_match(rest));
                prop_assert_eq!(cut_switch(&text), expected.unwrap_or(""));
            }
        }
    }
}
