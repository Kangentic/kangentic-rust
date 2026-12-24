//! The codes the Reset terminal action writes, so that a screen a program left in a strange state works
//! again.

const INPUT_MODES_OFF: &str = "\x1b[?1;9;1000;1002;1003;1004;1005;1006;1015;1016;2004l";
const NUMERIC_KEYPAD: &str = "\x1b>";
const SHOW_CURSOR: &str = "\x1b[?25h";
const LEAVE_ALT_SCREEN: &str = "\x1b[?1049l";
const DISPLAY_STATE_RESET: &str = "\x1b[r\x1b[?6l\x1b[0m\x1b(B\x0f\x1b[4l\x1b[?7h\x1b[?2026l";

/// Where the cursor is on the screen, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalCursor {
    pub row: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalModeReset {
    /// The program that turned the mouse and paste modes on is still running, so they stay.
    pub keep_input_modes: bool,
    pub leave_alt_screen: bool,
    /// Where the cursor goes back to. The reset of the scroll region moves it.
    pub cursor: TerminalCursor,
}

#[must_use]
pub fn build_terminal_mode_reset(reset: TerminalModeReset) -> String {
    let mut codes = String::new();
    if reset.leave_alt_screen {
        codes.push_str(LEAVE_ALT_SCREEN);
    }
    if !reset.keep_input_modes {
        codes.push_str(INPUT_MODES_OFF);
        codes.push_str(NUMERIC_KEYPAD);
        codes.push_str(SHOW_CURSOR);
    }
    codes.push_str(DISPLAY_STATE_RESET);
    codes.push_str(&format!(
        "\x1b[{};{}H",
        reset.cursor.row + 1,
        reset.cursor.col + 1
    ));
    codes
}
