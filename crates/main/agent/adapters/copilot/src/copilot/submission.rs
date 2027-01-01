//! Whether a command the app typed reached Copilot, which notes each one in a file.

use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_domain::js;
use serde_json::Value;

use super::home::copilot_home_directory;
use crate::Machine;
use crate::json::parse_record;
use crate::machine::modified_ms;

/// How much older than the command the file may be, because clocks are rough.
const SENT_AT_TOLERANCE_MS: f64 = 50.0;
/// Newer ones are first.
const RECENT_ENTRY_LIMIT: usize = 5;
pub(super) const COPILOT_HISTORY_FILE_NAME: &str = "command-history-state.json";

/// `resolveCopilotHistoryPath(place)`
#[must_use]
pub fn copilot_history_path(machine: &Machine, place: Option<&CliPlace>) -> String {
    let home = copilot_home_directory(machine, place);
    machine.platform.join(&[&home, COPILOT_HISTORY_FILE_NAME])
}

/// `readRecentCopilotCommands(raw)`. `None` when the text is not such a file.
#[must_use]
pub fn read_recent_copilot_commands(raw: &str) -> Option<Vec<String>> {
    let history = parse_record(raw)?;
    let history = history.get("commandHistory")?.as_array()?;
    let commands = history.iter().filter_map(Value::as_str);
    Some(
        commands
            .take(RECENT_ENTRY_LIMIT)
            .map(str::to_owned)
            .collect(),
    )
}

/// `historyFileConfirms(filePath, expected, sentAt)`, where `expected` is trimmed.
#[must_use]
pub fn copilot_history_confirms(
    disk: &dyn Disk,
    path: &str,
    expected: &str,
    sent_at_ms: f64,
) -> bool {
    let is_recent = |changed_ms: f64| changed_ms >= sent_at_ms - SENT_AT_TOLERANCE_MS;
    if !disk
        .stat(path)
        .is_ok_and(|stat| is_recent(modified_ms(&stat)))
    {
        return false;
    }
    let raw = disk.read_text(path).ok();
    let recent = raw
        .and_then(|raw| read_recent_copilot_commands(&raw))
        .unwrap_or_default();
    recent.iter().any(|entry| js::trim(entry) == expected)
}
