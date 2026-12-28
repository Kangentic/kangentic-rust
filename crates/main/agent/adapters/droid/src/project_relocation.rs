//! `project-relocation.ts`

use kangentic_agent_launch::folders::{collect_relocation_pairs, rename_or_merge_directory};

use super::session_id_capture::cwd_to_session_slug;
use crate::Machine;

/// Takes Droid's conversations along when a project moves: those of the project, and of each of its worktrees. Nothing
/// is deleted, and one that cannot be moved does not stop the others. It blocks.
pub fn migrate_droid_project_data(
    machine: &Machine,
    old_project_path: &str,
    new_project_path: &str,
) {
    let folder_of = |project: &str| {
        let slug = cwd_to_session_slug(project);
        machine.join(&[&machine.home, ".factory", "sessions", &slug])
    };
    let disk = &*machine.disk;
    for pair in collect_relocation_pairs(
        disk,
        machine.platform,
        old_project_path,
        new_project_path,
        &[],
    ) {
        let (old, new) = (folder_of(&pair.old_absolute), folder_of(&pair.new_absolute));
        if let Err(error) = rename_or_merge_directory(disk, machine.platform, &old, &new) {
            tracing::warn!(
                "[DROID_RELOCATE] Failed to migrate sessions for {}: {error}",
                pair.old_absolute
            );
        }
    }
}
