//! Where Cursor keeps a conversation: under the name of the folder it was started in.

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir, cli_path_for_target};

use crate::Machine;
use crate::text::filled;

/// `cursorProjectSlug(cwd)`: the letters and digits of a path, with one `-` for all between them.
#[must_use]
pub fn cursor_project_slug(cwd: &str) -> String {
    let words = cwd.split(|character: char| !character.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join("-")
}

/// `cursorTranscriptFilePath(cwd, agentSessionId, place)`
#[must_use]
pub fn cursor_transcript_file_path(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    let platform = machine.platform;
    let slug = match place {
        Some(_) => cursor_project_slug(&cli_path_for_target(cwd, place, platform)),
        None => cursor_project_slug(cwd),
    };
    platform.join(&[
        cli_home_dir(place, &machine.home),
        ".cursor",
        "projects",
        &slug,
        "agent-transcripts",
        agent_session_id,
        &format!("{agent_session_id}.jsonl"),
    ])
}

/// `locateCursorTranscriptFile(agentSessionId, cwd, place, reportedPath)`: the file that can be read, first where
/// Cursor would keep it, and then where a hook said it is.
#[must_use]
pub fn locate_cursor_transcript_file(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> Option<String> {
    let can_be_read = |path: &str| machine.disk.open(path).is_ok();
    let derived = cursor_transcript_file_path(machine, cwd, agent_session_id, place);
    if can_be_read(&derived) {
        return Some(derived);
    }
    let reported = filled(reported_path).filter(|path| *path != derived && can_be_read(path));
    reported.map(str::to_owned)
}

/// `resolveCursorTranscriptReadPath(agentSessionId, cwd, place, reportedPath)`: also a path where nothing is yet.
#[must_use]
pub fn resolve_cursor_transcript_read_path(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> String {
    locate_cursor_transcript_file(machine, agent_session_id, cwd, place, reported_path)
        .unwrap_or_else(|| cursor_transcript_file_path(machine, cwd, agent_session_id, place))
}
