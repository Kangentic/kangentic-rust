//! `remote-presence.ts`: which commits no remote has.

use std::collections::HashSet;

use indexmap::IndexSet;
use kangentic_shared_domain::js;

use crate::state::worktree_porcelain::lines;
use crate::worktrees::Worktrees;

/// How many commits git looks at.
const MAX_WALK: u32 = 2000;

impl Worktrees {
    /// `commitsMissingFromRemotes(repoCwd, shas)`. `None` when git does not say.
    pub async fn commits_missing_from_remotes(
        &self,
        repo_cwd: &str,
        shas: &[String],
    ) -> Option<IndexSet<String>> {
        if shas.is_empty() {
            return Some(IndexSet::new());
        }
        let limit = format!("--max-count={MAX_WALK}");
        let args: Vec<&str> = ["rev-list", &limit]
            .into_iter()
            .chain(shas.iter().map(String::as_str))
            .chain(["--not", "--remotes"])
            .collect();
        let output = self.raw(repo_cwd, &args).await.ok()?;
        let wanted: HashSet<&str> = shas.iter().map(String::as_str).collect();
        let missing = lines(&output)
            .map(js::trim)
            .filter(|sha| !sha.is_empty() && wanted.contains(sha));
        Some(missing.map(str::to_owned).collect())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::{Repository, real_worktrees};

    #[tokio::test]
    async fn names_the_commits_that_were_never_pushed() {
        let worktrees = real_worktrees();
        let origin = Repository::new();
        let pushed = origin.commit_file("pushed");
        let clone = origin.clone_here();
        let local = clone.commit_file("local");
        let shas = [pushed, local.clone()];
        let missing = worktrees
            .commits_missing_from_remotes(&clone.path(), &shas)
            .await
            .unwrap();
        assert_eq!(missing.into_iter().collect::<Vec<_>>(), [local]);
        let none = worktrees
            .commits_missing_from_remotes("/no/such/folder", &[])
            .await;
        assert!(none.unwrap().is_empty());
        let unknown = ["f".repeat(40)];
        let answer = worktrees
            .commits_missing_from_remotes(&clone.path(), &unknown)
            .await;
        assert!(answer.is_none());
    }
}
