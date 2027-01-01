//! What the connectors ask about a repository's remotes.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_git_worktrees::Worktrees;
pub use kangentic_git_worktrees::git::git_remotes::GitRemote;

/// `git-remotes.ts`, as far as pull requests need it. [`Worktrees`] is the one of the app.
pub trait Remotes: Send + Sync {
    /// `readRemotes(repoCwd)`: the remotes, `origin` first. `None` when git does not say.
    fn read_remotes<'call>(
        &'call self,
        repo_cwd: &'call str,
    ) -> BoxFuture<'call, Option<Arc<[GitRemote]>>>;

    /// `readRemoteUrls(repoCwd)`: where they fetch from.
    fn read_remote_urls<'call>(
        &'call self,
        repo_cwd: &'call str,
    ) -> BoxFuture<'call, Option<Vec<String>>> {
        Box::pin(async move {
            let remotes = self.read_remotes(repo_cwd).await?;
            Some(remotes.iter().map(|remote| remote.url.clone()).collect())
        })
    }
}

impl Remotes for Worktrees {
    fn read_remotes<'call>(
        &'call self,
        repo_cwd: &'call str,
    ) -> BoxFuture<'call, Option<Arc<[GitRemote]>>> {
        Box::pin(Self::read_remotes(self, repo_cwd))
    }
}
