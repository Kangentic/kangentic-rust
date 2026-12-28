//! `startup-failure.ts`: what a Kilo that ended at once says about it.

use kangentic_agent_launch::terminal::{FINAL_LINES, final_lines_of};

use super::session_id::is_kilo_session_id;

const RESUME_MISS_LEAD: &str = "Error: Session not found: ";

/// `kiloNamesMissingConversation(finalOutput, agentSessionId)`
#[must_use]
pub fn kilo_names_missing_conversation(final_output: &str, agent_session_id: &str) -> bool {
    final_lines_of(final_output, FINAL_LINES)
        .iter()
        .any(|line| line.strip_prefix(RESUME_MISS_LEAD) == Some(agent_session_id))
}

/// `describeKiloStartupFailure(finalOutput, exitCode)`. The exit code says nothing more.
#[must_use]
pub fn describe_kilo_startup_failure(final_output: &str) -> Option<String> {
    let missing = final_lines_of(final_output, FINAL_LINES)
        .into_iter()
        .find_map(|line| {
            let id = line.strip_prefix(RESUME_MISS_LEAD)?;
            is_kilo_session_id(id).then(|| id[..12].to_owned())
        })?;
    Some(format!(
        "Kilo CLI found no session to resume ({missing}). Its database was cleared or moved. Move the task to To Do and back to start fresh."
    ))
}
