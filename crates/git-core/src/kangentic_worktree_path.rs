//! `kangentic-worktree-path.ts`

/// `path.replace(/\\/g, '/').split('/').filter(Boolean)`
pub(crate) fn path_segments(path: &str) -> Vec<&str> {
    path.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// `isKangenticWorktree(projectPath)`: whether the folder is right inside a project's `.kangentic/worktrees`.
#[must_use]
pub fn is_kangentic_worktree(project_path: &str) -> bool {
    matches!(
        path_segments(project_path).as_slice(),
        [.., ".kangentic", "worktrees", _]
    )
}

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
