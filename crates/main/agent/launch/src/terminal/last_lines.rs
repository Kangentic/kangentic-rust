//! The last lines of an agent that exited, which say why.

use kangentic_shared_content::error_reporting::user_configuration_error::{
    UserSetupFailure, UserSetupMatch,
};
use kangentic_shared_domain::terminal::readable_terminal_text;

use crate::js::{self, Pattern};

/// How much of the output is read, from its end.
pub const FINAL_OUTPUT_TAIL_CHARACTERS: usize = 20_000;
/// How many lines most agents look at.
pub const FINAL_LINES: usize = 12;

/// The last lines with any text, the newest first. A count of 0 gives all of them, as `slice(-0)` does.
#[must_use]
pub fn final_lines_of(final_output: &str, line_count: usize) -> Vec<String> {
    static LINE_END: Pattern = Pattern::new(r"\r?\n|\r");
    let readable =
        readable_terminal_text(&js::last_units(final_output, FINAL_OUTPUT_TAIL_CHARACTERS));
    let lines = LINE_END.replace_all(&readable, |_, _| "\n".to_owned());
    lines
        .split('\n')
        .map(js::trim)
        .filter(|line| !line.is_empty())
        .rev()
        .take(if line_count == 0 {
            usize::MAX
        } else {
            line_count
        })
        .map(str::to_owned)
        .collect()
}

/// The newest of the last lines that one of the agent's own sentences about signing in matches.
#[must_use]
pub fn identify_login_failure(
    final_output: &str,
    is_sentence: impl Fn(&str) -> bool,
) -> Option<UserSetupMatch> {
    let line = final_lines_of(final_output, FINAL_LINES)
        .into_iter()
        .find(|line| is_sentence(line))?;
    Some(UserSetupMatch {
        failure: UserSetupFailure::LoginRequired,
        line,
    })
}
