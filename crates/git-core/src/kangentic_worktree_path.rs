//! `kangentic-worktree-path.ts`

/// `path.replace(/\\/g, '/').split('/').filter(Boolean)`
pub(crate) fn path_segments(path: &str) -> Vec<&str> {
    path.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// `isKangenticWorktree(projectPath)`: whether the folder is right inside a project's `.kangentic/worktrees`.
pub use kangentic_shared_domain::git::is_worktree_path as is_kangentic_worktree;

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn knows_a_worktree_by_its_place() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "kangentic-worktree") {
            case.assert_returns(&is_kangentic_worktree(&case.argument::<String>(0)));
        }
    }
}
