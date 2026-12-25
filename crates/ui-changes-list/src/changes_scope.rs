//! What the panel compares: `changes-scope.ts`.

use kangentic_shared_types::{ChangesFileGroup, GitDiffFileEntry, GitDiffScope};

/// What the panel's own control offers. The staged changes are a group in `Working`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiveChangesScope {
    Working,
    Branch,
}

impl From<LiveChangesScope> for GitDiffScope {
    fn from(scope: LiveChangesScope) -> Self {
        match scope {
            LiveChangesScope::Working => Self::Working,
            LiveChangesScope::Branch => Self::Branch,
        }
    }
}

/// What a saved choice opens as. An older version could save `Staged`.
#[must_use]
pub fn to_live_scope(saved: Option<GitDiffScope>) -> LiveChangesScope {
    match saved {
        Some(GitDiffScope::Branch) => LiveChangesScope::Branch,
        _ => LiveChangesScope::Working,
    }
}

/// What a file of this group is read with.
#[must_use]
pub fn scope_for_group(scope: LiveChangesScope, group: ChangesFileGroup) -> GitDiffScope {
    match (scope, group) {
        (LiveChangesScope::Working, ChangesFileGroup::Staged) => GitDiffScope::Staged,
        _ => scope.into(),
    }
}

/// The paths git has to be told for these rows. A renamed file is two entries of the index, so it takes both of its
/// paths.
#[must_use]
pub fn staging_paths(paths: &[String], group_files: &[GitDiffFileEntry]) -> Vec<String> {
    let mut named: Vec<String> = Vec::new();
    let mut add = |path: &String| {
        if !named.contains(path) {
            named.push(path.clone());
        }
    };
    for path in paths {
        add(path);
        let old_path = group_files
            .iter()
            .find(|file| file.path == *path)
            .and_then(|file| file.old_path.as_ref())
            .filter(|old_path| !old_path.is_empty());
        if let Some(old_path) = old_path {
            add(old_path);
        }
    }
    named
}
