//! `history-view.ts`: the view in which Claude Code writes the whole conversation into the terminal.

use kangentic_shared_domain::js;

/// `CLAUDE_HISTORY_VIEW.toggleKeys`: Ctrl+O, which opens the view and closes it.
pub const CLAUDE_HISTORY_TOGGLE_KEYS: &str = "\x0f";
/// `CLAUDE_HISTORY_VIEW.writeOutKeys`
pub const CLAUDE_HISTORY_WRITE_OUT_KEYS: &str = "[";

const FOOTER: &str = "Showing detailed transcript";

fn is_space(character: char) -> bool {
    js::trim(character.encode_utf8(&mut [0; 4])).is_empty()
}

/// `/^(?:[^·]{1,40}\s·\s)?Showing detailed transcript/`: the footer, which has the state of a running turn before it.
/// JavaScript counts an emoji as two of the 40.
fn is_footer(row: &str) -> bool {
    if row.starts_with(FOOTER) {
        return true;
    }
    let Some((state, rest)) = row.split_once('·') else {
        return false;
    };
    let state = state.strip_suffix(is_space);
    let is_state = state.is_some_and(|state| (1..=40).contains(&js::length(state)));
    let rest = rest.strip_prefix(is_space);
    is_state && rest.is_some_and(|rest| rest.starts_with(FOOTER))
}

/// `CLAUDE_HISTORY_VIEW.isShowing(screenRows)`
#[must_use]
pub fn is_claude_history_view_showing<Row: AsRef<str>>(screen_rows: &[Row]) -> bool {
    let mut rows = screen_rows.iter().map(|row| js::trim_start(row.as_ref()));
    rows.rfind(|row| !row.is_empty()).is_some_and(is_footer)
}
