//! `worktree-folder.ts`: the name of the folder a worktree is in.

use kangentic_agent_common::Platform;

use crate::worktree::kangentic_worktree_path::path_segments;

/// `worktreeFolderFromPath(worktreePath)`
#[must_use]
pub fn worktree_folder_from_path(worktree_path: Option<&str>) -> Option<String> {
    path_segments(worktree_path?).pop().map(str::to_owned)
}

/// `worktreeFolderUnderRoot(worktreesRoot, candidatePath)`: the folder, when it is right inside the root.
#[must_use]
pub fn worktree_folder_under_root(
    worktrees_root: &str,
    candidate_path: Option<&str>,
    platform: Platform,
) -> Option<String> {
    let candidate_path = candidate_path?;
    let comparable = |path: &str| {
        if platform.is_windows() {
            path.to_lowercase()
        } else {
            path.to_owned()
        }
    };
    let (root, candidate) = (comparable(worktrees_root), comparable(candidate_path));
    match path_segments(&candidate).as_slice() {
        [parent @ .., _] if parent == path_segments(&root) => {
            worktree_folder_from_path(Some(candidate_path))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn names_the_folder() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "worktree-folder-from-path") {
            case.assert_returns(&worktree_folder_from_path(
                case.argument::<Option<String>>(0).as_deref(),
            ));
        }
    }

    #[test]
    fn names_only_a_folder_right_inside_the_root() {
        for (fixture, platform) in [
            ("worktree-folder-under-root-win32", Platform::Windows),
            ("worktree-folder-under-root-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                case.assert_returns(&worktree_folder_under_root(
                    &case.argument::<String>(0),
                    case.argument::<Option<String>>(1).as_deref(),
                    platform,
                ));
            }
        }
    }
}
