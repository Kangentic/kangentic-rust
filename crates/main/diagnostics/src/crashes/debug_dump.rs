//! Where the activity engine writes its snapshots for debugging, if anywhere.

use kangentic_agent_common::Platform;
use kangentic_agent_common::node_path::WorkingDirectory;

/// The variable that names the data folder of a second copy of the app.
pub const DATA_DIRECTORY_VARIABLE: &str = "KANGENTIC_DATA_DIR";

/// What the app knows when a snapshot is written. It is read again for every snapshot, so the setting can be
/// turned on and off while a session runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DebugDumpFacts<'a> {
    /// `developer.activityDebugOverlay`
    pub overlay_enabled: bool,
    /// The folder of the open project.
    pub project_root: Option<&'a str>,
    /// The value of [`DATA_DIRECTORY_VARIABLE`].
    pub data_directory: Option<&'a str>,
}

/// The folder for the snapshots, or `None` to write none.
#[must_use]
pub fn resolve_debug_dump_directory<D: WorkingDirectory + ?Sized>(
    facts: DebugDumpFacts<'_>,
    platform: Platform,
    working_directory: &D,
) -> Option<String> {
    if facts.overlay_enabled
        && let Some(root) = facts.project_root.filter(|root| !root.is_empty())
    {
        return Some(platform.join(&[root, ".kangentic", "debug"]));
    }
    let data_directory = facts
        .data_directory
        .filter(|directory| !directory.is_empty())?;
    Some(platform.resolve_from(working_directory, &[data_directory, "..", "debug"]))
}
