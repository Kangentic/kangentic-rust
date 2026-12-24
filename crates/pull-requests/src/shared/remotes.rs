//! What the connectors ask about a repository's remotes.

use futures_util::future::BoxFuture;

/// `GitRemote`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRemote {
    /// Its name, such as `origin`.
    pub name: String,
    /// Where it fetches from.
    pub url: String,
}

/// `git-remotes.ts`, as far as pull requests need it.
pub trait Remotes: Send + Sync {
    /// `readRemotes(repoCwd)`: the remotes, `origin` first. `None` when git does not say.
    fn read_remotes<'call>(&'call self, repo_cwd: &'call str) -> BoxFuture<'call, Option<Vec<GitRemote>>>;

    /// `readRemoteUrls(repoCwd)`: where they fetch from.
    fn read_remote_urls<'call>(&'call self, repo_cwd: &'call str) -> BoxFuture<'call, Option<Vec<String>>> {
        Box::pin(async move {
            let remotes = self.read_remotes(repo_cwd).await?;
            Some(remotes.into_iter().map(|remote| remote.url).collect())
        })
    }
}
