//! `remote-git-probe.ts`: what a folder of another computer is to git.

use std::time::Duration;

use futures_util::future::try_join4;
use kangentic_git_core::GitError;
use kangentic_git_core::process::remote_git::RemoteGitRunner;
use kangentic_shared_domain::js;

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// `HostGitProbe`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostGitProbe {
    /// The folder is the top of a repository.
    pub is_git_repo: bool,
    /// It is a worktree of one.
    pub is_inside_worktree: bool,
    /// There is a commit.
    pub has_commits: bool,
    /// The branch it is on.
    pub current_branch: Option<String>,
}

/// `probeGitOnHost(runner)`
///
/// # Errors
/// When the other computer cannot be asked.
pub async fn probe_git_on_host(runner: &dyn RemoteGitRunner) -> Result<HostGitProbe, GitError> {
    // What git printed, when it went well.
    let read = async |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let result = runner.run(&args, Some(PROBE_TIMEOUT)).await?;
        let text = js::trim(&String::from_utf8_lossy(&result.stdout)).to_owned();
        Ok::<_, GitError>((result.code == 0).then_some(text))
    };
    let is_inside = read(&["rev-parse", "--is-inside-work-tree"]).await?;
    let prefix = match is_inside {
        Some(_) => read(&["rev-parse", "--show-prefix"]).await?,
        None => None,
    };
    if is_inside.as_deref() != Some("true") || prefix.as_deref() != Some("") {
        return Ok(HostGitProbe::default());
    }
    let (git_dir, common_dir, head, branch) = try_join4(
        read(&["rev-parse", "--git-dir"]),
        read(&["rev-parse", "--git-common-dir"]),
        read(&["rev-parse", "--verify", "--quiet", "HEAD"]),
        read(&["symbolic-ref", "--short", "-q", "HEAD"]),
    )
    .await?;
    Ok(HostGitProbe {
        is_git_repo: true,
        is_inside_worktree: git_dir.is_some() && common_dir.is_some() && git_dir != common_dir,
        has_commits: head.is_some(),
        current_branch: branch.filter(|branch| !branch.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Repository, ScriptedRemote, TempFolder};

    async fn probe(folder: &str) -> HostGitProbe {
        probe_git_on_host(&*ScriptedRemote::running_git_in(folder))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn says_what_git_says_of_each_folder() {
        let plain = TempFolder::new();
        assert_eq!(probe(&plain.path()).await, HostGitProbe::default());
        let repository = Repository::new();
        let unborn = probe(&repository.path()).await;
        assert!(unborn.is_git_repo && !unborn.has_commits && !unborn.is_inside_worktree);
        repository.commit_file("first");
        let committed = HostGitProbe {
            is_git_repo: true,
            is_inside_worktree: false,
            has_commits: true,
            current_branch: Some("main".to_owned()),
        };
        assert_eq!(probe(&repository.path()).await, committed);
        repository.make_folder("packages/app");
        assert!(!probe(&repository.at("packages/app")).await.is_git_repo);
        let linked = repository.at("linked");
        repository.git(&["worktree", "add", "-q", "-b", "side", &linked]);
        let linked = probe(&linked).await;
        assert!(linked.is_git_repo && linked.is_inside_worktree);
    }

    #[tokio::test]
    async fn a_link_that_is_down_is_no_answer() {
        let down = ScriptedRemote::answering(|_| Err("The link to the host is down."));
        let error = probe_git_on_host(&*down).await.unwrap_err();
        assert_eq!(error.to_string(), "The link to the host is down.");
    }

    #[tokio::test]
    async fn a_folder_of_gits_own_is_no_repository_and_a_commit_is_no_branch() {
        let repository = Repository::new();
        repository.commit_file("first");
        assert_eq!(probe(&repository.at(".git")).await, HostGitProbe::default());
        repository.git(&["checkout", "-q", "--detach"]);
        let detached = probe(&repository.path()).await;
        assert!(detached.is_git_repo && detached.has_commits);
        assert_eq!(detached.current_branch, None);
    }
}
