//! What the connectors ask about a repository's remotes.

use futures_util::future::BoxFuture;

/// `git-remotes.ts`, as far as the connectors need it.
pub trait Remotes: Send + Sync {
    /// `readRemoteUrls(repoCwd)`: where the remotes fetch from, `origin` first. `None` when git does not say.
    fn read_remote_urls<'call>(&'call self, repo_cwd: &'call str) -> BoxFuture<'call, Option<Vec<String>>>;
}
