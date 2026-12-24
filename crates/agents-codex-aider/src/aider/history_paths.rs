//! `history-paths.ts`: where Aider keeps the conversation of a session.

use kangentic_agent_common::Platform;

use crate::shared::filled;

/// The file Aider itself picks, which a session with no id has.
pub const AIDER_DEFAULT_HISTORY_FILE: &str = ".aider.chat.history.md";

/// `aiderHistoryFileName(agentSessionId)`. Each UTF-16 unit a file name may not hold becomes a `-`.
#[must_use]
pub fn aider_history_file_name(agent_session_id: Option<&str>) -> String {
    let Some(id) = filled(agent_session_id) else {
        return AIDER_DEFAULT_HISTORY_FILE.to_owned();
    };
    let mut name = String::from(".aider.chat.history.");
    for character in id.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
            name.push(character);
        } else {
            name.extend(std::iter::repeat_n('-', character.len_utf16()));
        }
    }
    name.push_str(".md");
    name
}

/// `aiderHistoryPath(cwd, agentSessionId)`
#[must_use]
pub fn aider_history_path(cwd: &str, agent_session_id: Option<&str>, platform: Platform) -> String {
    platform.join(&[cwd, &aider_history_file_name(agent_session_id)])
}
