//! The previews that run now: the app started from a worktree, with this server in it.

pub mod clones;
pub mod instances;
pub mod lockfile;
pub mod stop;

use kangentic_agent_common::Platform;

/// A task, as far as the title of a preview needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeTask {
    pub title: String,
    pub display_id: Option<i64>,
}

/// `resolvePreviewTaskLabel(worktreePath)`: what the title bar of a preview calls its task.
///
/// `find` is `findTaskByWorktreePath` on a data folder. The original always asks the folder of the installed
/// app, where the task of a preview is. This port must never open that one, so the caller says which.
#[must_use]
pub fn preview_task_label(
    worktree_path: &str,
    find: impl FnOnce(&str) -> Option<WorktreeTask>,
) -> Option<String> {
    let task = find(worktree_path)?;
    Some(match task.display_id {
        Some(display_id) => format!("#{display_id} - {}", task.title),
        None => task.title,
    })
}

/// The names of a folder in the order Node gives them. It sorts them itself, but for Windows, which hands them
/// out in the order of the disk.
fn in_node_order(mut names: Vec<String>, platform: Platform) -> Vec<String> {
    if !platform.is_windows() {
        names.sort_unstable();
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_the_names_of_a_folder_where_node_does() {
        let sorted = |platform| {
            in_node_order(
                ["b", "a10", "B", "a2"].map(str::to_owned).to_vec(),
                platform,
            )
        };
        assert_eq!(sorted(Platform::Linux), ["B", "a10", "a2", "b"]);
        assert_eq!(sorted(Platform::Windows), ["b", "a10", "B", "a2"]);
    }

    /// The titles `tests/unit/preview-task-title.test.ts` expects. How the task is found is not tested here.
    #[test]
    fn puts_the_number_of_the_task_before_its_title() {
        let label = |display_id| {
            preview_task_label("/repo/.kangentic/worktrees/412", |path| {
                assert_eq!(path, "/repo/.kangentic/worktrees/412");
                let title = "Fix the thing".to_owned();
                Some(WorktreeTask { title, display_id })
            })
        };
        assert_eq!(label(Some(412)).as_deref(), Some("#412 - Fix the thing"));
        assert_eq!(label(None).as_deref(), Some("Fix the thing"));
        assert_eq!(preview_task_label("", |_| None), None);
    }
}
