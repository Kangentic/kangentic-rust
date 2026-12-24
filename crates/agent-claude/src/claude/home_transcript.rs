//! `home-transcript.ts`: a conversation in one home of Claude.

use kangentic_agent_common::files::EntryKind;

use crate::Machine;

use super::transcript_parser::claude_project_slug;

/// `SESSION_ID_PATTERN` and `SLUG_PATTERN`: letters, digits and dashes, and no dash first. Nothing else is used as
/// the name of a file.
pub(crate) fn is_plain_name(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '-')
}

/// The conversation's file in this home: in the folder for `cwd`, or in any other for one that last ran elsewhere.
///
/// It asks the disk each time.
/// [`ClaudeTranscriptLocator`](super::transcript_locator::ClaudeTranscriptLocator), for those who only read, looks in
/// the user's own home and remembers what it did not find.
#[must_use]
pub fn find_transcript_in_home(
    machine: &Machine,
    home: &str,
    cwd: &str,
    agent_session_id: &str,
) -> Option<String> {
    let file_name = format!("{agent_session_id}.jsonl");
    let projects = machine.join(&[home, "projects"]);
    let is_file = |path: &String| {
        let stat = machine.disk.stat(path);
        stat.is_ok_and(|stat| stat.kind == EntryKind::File)
    };
    let expected = machine.join(&[&projects, &claude_project_slug(cwd), &file_name]);
    if is_file(&expected) {
        return Some(expected);
    }
    let folders = machine.disk.names_in(&projects).ok()?;
    let mut candidates = folders
        .iter()
        .map(|folder| machine.join(&[&projects, folder, &file_name]));
    candidates.find(is_file)
}
