//! What the sweeps ask git about the default branch of a project.

use indexmap::IndexMap;
use kangentic_retrieval_index::branch_git::{BranchGit, BranchGitError, BranchHead, TreeEntry};

use crate::commit::{COMMIT_LOG_FORMAT, CommitEntry, parse_commit_log};

/// The default branch of a project. [`BranchGit`] is the real one.
pub trait DefaultBranch: Send + Sync {
    /// Where the branch is. None for a folder without one.
    fn read_head(
        &self,
        project_path: &str,
        base_branch: &str,
    ) -> impl Future<Output = Option<BranchHead>> + Send;

    /// The commits up to `head`, the newest first, without those that came in by a merge. Only the ones after
    /// `since` when it is given.
    fn read_log(
        &self,
        project_path: &str,
        head: &str,
        since: Option<&str>,
        max_count: usize,
    ) -> impl Future<Output = Result<Vec<CommitEntry>, BranchGitError>> + Send;

    /// Whether `head` has this commit in its past.
    fn is_ancestor(
        &self,
        project_path: &str,
        commit: &str,
        head: &str,
    ) -> impl Future<Output = bool> + Send;

    /// Every file of a commit.
    fn list_tree(
        &self,
        project_path: &str,
        commit: &str,
    ) -> impl Future<Output = Result<Vec<TreeEntry>, BranchGitError>> + Send;

    /// The content of these files. One that git does not have is left out.
    fn read_blobs(
        &self,
        project_path: &str,
        blobs: &[String],
    ) -> impl Future<Output = Result<IndexMap<String, Vec<u8>>, BranchGitError>> + Send;
}

impl DefaultBranch for BranchGit {
    async fn read_head(&self, project_path: &str, base_branch: &str) -> Option<BranchHead> {
        self.read_branch_head(project_path, base_branch).await
    }

    async fn read_log(
        &self,
        project_path: &str,
        head: &str,
        since: Option<&str>,
        max_count: usize,
    ) -> Result<Vec<CommitEntry>, BranchGitError> {
        let max_count = format!("--max-count={max_count}");
        let format = format!("--format={COMMIT_LOG_FORMAT}");
        let range = since.map_or_else(|| head.to_owned(), |since| format!("{since}..{head}"));
        let args = ["log", "--first-parent", &max_count, &format, &range];
        Ok(parse_commit_log(&self.run(project_path, &args).await?))
    }

    async fn is_ancestor(&self, project_path: &str, commit: &str, head: &str) -> bool {
        let args = ["merge-base", "--is-ancestor", commit, head];
        self.run(project_path, &args).await.is_ok()
    }

    async fn list_tree(
        &self,
        project_path: &str,
        commit: &str,
    ) -> Result<Vec<TreeEntry>, BranchGitError> {
        Ok(Self::list_tree(self, project_path, commit).await?)
    }

    async fn read_blobs(
        &self,
        project_path: &str,
        blobs: &[String],
    ) -> Result<IndexMap<String, Vec<u8>>, BranchGitError> {
        Self::read_blobs(self, project_path, blobs).await
    }
}
