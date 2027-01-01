//! `local-only-commits.ts`: how many commits a move to Done would lose.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{BoxFuture, try_join_all};
use indexmap::IndexSet;
use kangentic_git_core::GitError;
use kangentic_git_core::error::Cause;
use kangentic_git_core::process::git_client::GitClient;
use kangentic_git_core::worktree::worktree_head::is_sha_shaped;
use kangentic_shared_domain::js;
use kangentic_shared_types::PRState;

use crate::state::work_state::{CreatePullRequestAvailability, PullRequestHeadLocation};
use crate::worktrees::Worktrees;

const PR_LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

/// What this crate asks about pull requests, which another crate knows.
pub trait PullRequests: Send + Sync {
    /// The state of `resolvePRByNumber(repoCwd, prNumber)`, or `None` when there is no such one.
    fn state_by_number<'a>(
        &'a self,
        repo_cwd: &'a str,
        number: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>>;

    /// `pullRequestIsForeignTo(url, repoCwd)`
    fn is_foreign_to<'a>(&'a self, url: &'a str, repo_cwd: &'a str) -> BoxFuture<'a, bool>;

    /// `createPullRequestAvailability(repoCwd)`
    fn create_availability<'a>(
        &'a self,
        repo_cwd: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability>;

    /// `pullRequestHeadLocation(repoCwd, repository)`
    fn head_location<'a>(
        &'a self,
        repo_cwd: &'a str,
        repository: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>>;
}

/// `PrMergeContext`: what a task knows of its pull request.
#[derive(Debug, Clone, Default)]
pub struct PrMergeContext {
    /// Its number.
    pub number: Option<f64>,
    /// What it was when last read.
    pub state: Option<PRState>,
    /// Where it is.
    pub url: Option<String>,
    /// The commits its branch was on.
    pub head_shas: Vec<String>,
}

/// `LocalBranch`: a branch that does not have to be checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBranch {
    /// Its name.
    pub name: String,
    /// The branch it was made from.
    pub base_branch: String,
}

/// What git printed, or `None` when it refused. Another computer that cannot be asked is no refusal.
fn unless_unavailable(answer: Result<String, GitError>) -> Result<Option<String>, GitError> {
    match answer {
        Ok(output) => Ok(Some(output)),
        Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
        Err(_) => Ok(None),
    }
}

/// The whole id of this commit, or `None` when the repository does not have it.
async fn existing_commit(git: &GitClient, sha: &str) -> Result<Option<String>, GitError> {
    let commit = format!("{sha}^{{commit}}");
    let output = git
        .raw(&["rev-parse", "--verify", "--quiet", &commit])
        .await;
    let full = unless_unavailable(output)?.map(|full| js::trim(&full).to_owned());
    Ok(full.filter(|full| is_sha_shaped(full)))
}

async fn existing_commits(git: &GitClient, shas: &[String]) -> Result<IndexSet<String>, GitError> {
    let shaped = shas.iter().filter(|sha| is_sha_shaped(sha));
    let resolved = try_join_all(shaped.map(|sha| existing_commit(git, sha)));
    Ok(resolved.await?.into_iter().flatten().collect())
}

async fn is_on_branch(git: &GitClient, branch: &str) -> bool {
    let head = git.raw(&["symbolic-ref", "--short", "-q", "HEAD"]).await;
    head.is_ok_and(|head| js::trim(&head) == branch)
}

/// `contentMergedShas(git, base, tip)`: the commits whose change is in the base under another id.
async fn content_merged_shas(git: &GitClient, base: &str, tip: &str) -> HashSet<String> {
    for upstream in [&format!("origin/{base}"), base] {
        if let Ok(output) = git.raw(&["cherry", "-v", upstream, tip]).await {
            return output
                .split('\n')
                .map(js::trim)
                .filter(|line| line.starts_with('-'))
                .filter_map(|line| {
                    line.split(js::is_space)
                        .filter(|part| !part.is_empty())
                        .nth(1)
                })
                .map(str::to_owned)
                .collect();
        }
    }
    HashSet::new()
}

async fn resolve_base_branch(git: &GitClient) -> String {
    let configured = git.raw(&["config", "kangentic.baseBranch"]).await;
    let configured = configured.map(|branch| js::trim(&branch).to_owned());
    configured
        .ok()
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| "main".to_owned())
}

impl Worktrees {
    /// `countLocalOnlyCommits(checkPath, pr, branch)`: the commits that are on no remote, and whose change is
    /// not in the base either.
    ///
    /// # Errors
    /// When git does not say which commits those are.
    pub async fn count_local_only_commits(
        &self,
        check_path: &str,
        pull_request: Option<&PrMergeContext>,
        branch: Option<&LocalBranch>,
    ) -> Result<usize, GitError> {
        let git = self.git().git_at(check_path).await?;
        let tip = branch.map_or_else(
            || "HEAD".to_owned(),
            |branch| format!("refs/heads/{}", branch.name),
        );
        let head_shas = pull_request.map_or(&[][..], |context| &context.head_shas);
        let pushed_heads = existing_commits(&git, head_shas).await?;
        let args: Vec<&str> = ["rev-list", &tip, "--not", "--remotes"]
            .into_iter()
            .chain(pushed_heads.iter().map(String::as_str))
            .collect();
        let output = git.raw(&args).await?;
        let local_only: Vec<&str> = output
            .split('\n')
            .map(js::trim)
            .filter(|sha| !sha.is_empty())
            .collect();
        if local_only.is_empty() {
            return Ok(0);
        }

        let base = match branch {
            Some(branch) => branch.base_branch.clone(),
            None => resolve_base_branch(&git).await,
        };
        let content_merged = content_merged_shas(&git, &base, &tip).await;
        let remaining = local_only
            .iter()
            .filter(|sha| !content_merged.contains(**sha))
            .count();
        if remaining == 0
            || pull_request.is_some_and(|context| context.state == Some(PRState::Merged))
        {
            return Ok(0);
        }

        let is_base = match branch {
            Some(branch) => branch.name == base,
            None => is_on_branch(&git, &base).await,
        };
        if !is_base {
            let reader = git.clone();
            let read_git = Arc::new(move |args: Vec<String>| {
                let git = reader.clone();
                Box::pin(async move { unless_unavailable(git.raw(&args).await) })
                    as BoxFuture<'static, _>
            });
            if self
                .git()
                .branch_adds_nothing(read_git, &base, &tip)
                .await?
            {
                return Ok(0);
            }
        }
        let is_merged = self
            .is_pull_request_merged_now(check_path, pull_request)
            .await;
        Ok(if is_merged { 0 } else { remaining })
    }

    async fn is_pull_request_merged_now(
        &self,
        check_path: &str,
        pull_request: Option<&PrMergeContext>,
    ) -> bool {
        let Some((context, number)) =
            pull_request.and_then(|context| Some((context, context.number?)))
        else {
            return false;
        };
        let pull_requests = &self.parts().pull_requests;
        if let Some(url) = context.url.as_ref().filter(|url| !url.is_empty())
            && pull_requests.is_foreign_to(url, check_path).await
        {
            return false;
        }
        let state = pull_requests.state_by_number(check_path, number);
        let state = tokio::time::timeout(PR_LOOKUP_TIMEOUT, state).await;
        matches!(state, Ok(Ok(Some(PRState::Merged))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        Repository, Said, ScriptedRemote, fake_worktrees_at_host, real_worktrees,
    };

    /// What git answers in a checkout with two commits that no remote has, unless a test says otherwise.
    #[derive(Clone)]
    struct Checkout {
        base: Option<&'static str>,
        head: Option<&'static str>,
        /// By the branch it compares with.
        cherry: Vec<(&'static str, &'static str)>,
        /// The trees of the tip, the base and their fork, and of the merge.
        content: Option<(&'static str, Said)>,
    }

    const BOTH_ABSENT: &str = "+ sha1 some subject\n+ sha2 some subject";
    const TREES: &str = "head-tree\nbase-tree\nfork-tree\n";

    impl Default for Checkout {
        fn default() -> Self {
            Self {
                base: Some("main"),
                head: None,
                cherry: vec![("origin/main", BOTH_ABSENT)],
                content: None,
            }
        }
    }

    impl Checkout {
        fn answer(&self, line: &str) -> Said {
            let prints = |text: Option<&str>| {
                text.map_or(Said::Refuses, |text| Said::Prints(text.to_owned()))
            };
            let words: Vec<&str> = line.split(' ').collect();
            match (words[0], &self.content) {
                ("rev-list", _) => prints(Some("sha1\nsha2")),
                ("config", _) => prints(self.base),
                ("symbolic-ref", _) => prints(self.head),
                ("cherry", _) => {
                    let found = self
                        .cherry
                        .iter()
                        .find(|(upstream, _)| *upstream == words[2]);
                    prints(found.map(|(_, output)| *output))
                }
                ("rev-parse", Some((trees, _))) if words[1] == "HEAD^{tree}" => prints(Some(trees)),
                ("rev-parse", Some(_)) => {
                    prints(Some(&format!("{}\n{}\n", "a".repeat(40), "b".repeat(40))))
                }
                ("merge-base", Some(_)) => prints(Some("fork-sha\n")),
                ("merge-tree", Some((_, merge))) => merge.clone(),
                _ => Said::Refuses,
            }
        }

        async fn count(
            &self,
            context: PrMergeContext,
        ) -> (Result<usize, String>, Vec<String>, Vec<String>) {
            let checkout = self.clone();
            let host = ScriptedRemote::playing(move |line| checkout.answer(line));
            let fake = fake_worktrees_at_host(&host);
            let folder = fake.host_folder("repo");
            fake.pull_requests.set(1.0, PRState::Open);
            fake.pull_requests.set(42.0, PRState::Merged);
            let count = fake
                .worktrees
                .count_local_only_commits(&folder, Some(&context), None)
                .await
                .map_err(|error| error.to_string());
            (count, host.asked(), fake.pull_requests.asked())
        }
    }

    fn pull_request(number: f64, state: PRState) -> PrMergeContext {
        PrMergeContext {
            number: Some(number),
            state: Some(state),
            ..PrMergeContext::default()
        }
    }

    async fn count(checkout: Checkout) -> usize {
        checkout.count(PrMergeContext::default()).await.0.unwrap()
    }

    #[tokio::test]
    async fn leaves_out_what_the_base_has_under_another_id() {
        assert_eq!(count(Checkout::default()).await, 2);
        let with = |cherry, base| Checkout {
            cherry,
            base,
            ..Checkout::default()
        };
        let mixed = "- sha1 some subject\n+ sha2 some subject";
        let all = "- sha1 some subject\n- sha2 some subject";
        assert_eq!(
            count(with(vec![("origin/main", mixed)], Some("main"))).await,
            1
        );
        assert_eq!(count(with(vec![("origin/main", all)], None)).await, 0);
        // No remote branch to compare with, and then no branch at all.
        assert_eq!(count(with(vec![("main", all)], Some("main"))).await, 0);
        assert_eq!(count(with(vec![], Some("main"))).await, 2);
        assert_eq!(
            count(with(vec![("origin/develop", all)], Some("develop\n"))).await,
            0
        );
    }

    #[tokio::test]
    async fn a_merged_pull_request_has_the_work() {
        let checkout = Checkout {
            content: Some((TREES, Said::Prints("some-other-tree\n".to_owned()))),
            ..Checkout::default()
        };
        // The stored state is enough, before anything else is asked.
        let (stored, asked, looked_up) = checkout.count(pull_request(42.0, PRState::Merged)).await;
        assert_eq!((stored, looked_up), (Ok(0), vec![]));
        assert!(
            !asked.iter().any(|line| line.starts_with("merge")),
            "{asked:?}"
        );
        // One that was merged since.
        let (fresh, _, looked_up) = checkout.count(pull_request(42.0, PRState::Open)).await;
        assert_eq!((fresh, looked_up), (Ok(0), vec!["state 42".to_owned()]));
        for (number, asked) in [(1.0, "state 1"), (9.0, "state 9")] {
            let (open, _, looked_up) = checkout.count(pull_request(number, PRState::Open)).await;
            assert_eq!((open, looked_up), (Ok(2), vec![asked.to_owned()]));
        }
    }

    #[tokio::test]
    async fn a_pull_request_of_another_repository_says_nothing() {
        let at = |url: &str| PrMergeContext {
            url: Some(url.to_owned()),
            ..pull_request(42.0, PRState::Open)
        };
        let foreign = "https://example.com/foreign/pull/42";
        let (count, _, asked) = Checkout::default().count(at(foreign)).await;
        assert_eq!((count, asked), (Ok(2), vec![format!("foreign {foreign}")]));
        let own = "https://example.com/own/pull/42";
        let (count, _, asked) = Checkout::default().count(at(own)).await;
        assert_eq!(count, Ok(0));
        assert_eq!(asked, [format!("foreign {own}"), "state 42".to_owned()]);
    }

    #[tokio::test]
    async fn a_branch_whose_merge_changes_nothing_loses_nothing() {
        let with = |merge: Said| Checkout {
            content: Some((TREES, merge)),
            ..Checkout::default()
        };
        let open = pull_request(42.0, PRState::Open);
        let (same, _, looked_up) = with(Said::Prints("base-tree\n".to_owned()))
            .count(open)
            .await;
        assert_eq!((same, looked_up), (Ok(0), vec![]));
        assert_eq!(count(with(Said::Refuses)).await, 2);
        // The host went away, which is no answer.
        let down = with(Said::Down("host is down"))
            .count(PrMergeContext::default())
            .await;
        assert_eq!(down.0, Err("host is down".to_owned()));
        // On the base itself every merge changes nothing.
        let on_base = Checkout {
            head: Some("main\n"),
            ..with(Said::Prints("base-tree\n".to_owned()))
        };
        assert_eq!(count(on_base).await, 2);
        let on_develop = Checkout {
            base: Some("develop"),
            ..with(Said::Prints("some-other-tree\n".to_owned()))
        };
        let (_, asked, _) = on_develop.count(PrMergeContext::default()).await;
        assert!(asked.contains(&"merge-tree --write-tree origin/develop HEAD".to_owned()));
    }

    /// A clone on the branch `feature`, whose two commits are one commit of the origin's `main`.
    fn squash_merged(label: &str) -> (Repository, Repository) {
        let origin = Repository::new_bare();
        let clone = Repository::new();
        clone.git(&["remote", "add", "origin", &origin.path()]);
        clone.write("notes.txt", &format!("{label}\none\ntwo\nthree\n"));
        clone.commit("initial");
        clone.git(&["push", "-q", "origin", "main"]);
        clone.git(&["checkout", "-q", "-b", "feature"]);
        clone.write("notes.txt", &format!("{label}\none changed\ntwo\nthree\n"));
        clone.commit("first");
        clone.write(
            "notes.txt",
            &format!("{label}\none changed\ntwo\nthree changed\n"),
        );
        clone.commit("second");
        clone.git(&["checkout", "-q", "main"]);
        clone.git(&["merge", "-q", "--squash", "feature"]);
        clone.commit("squashed");
        clone.git(&["push", "-q", "origin", "main"]);
        clone.git(&["checkout", "-q", "feature"]);
        (clone, origin)
    }

    #[tokio::test]
    async fn real_git_clears_a_squash_merge() {
        let worktrees = real_worktrees();
        let (clone, _origin) = squash_merged("checked out");
        let path = clone.path();
        let count = async |branch: Option<&str>| {
            let branch = branch.map(|name| LocalBranch {
                name: name.to_owned(),
                base_branch: "main".to_owned(),
            });
            worktrees
                .count_local_only_commits(&path, None, branch.as_ref())
                .await
                .unwrap()
        };
        assert_eq!(count(None).await, 0);
        clone.commit_file("after the squash");
        // All or nothing, so the two that were squashed count with the new one.
        assert_eq!(count(None).await, 3);
        clone.git(&["checkout", "-q", "main"]);
        // A tag of the same name is not the branch.
        clone.git(&["tag", "feature"]);
        assert_eq!((count(None).await, count(Some("feature")).await), (0, 3));
        clone.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
        assert_eq!(count(Some("main")).await, 2);
        clone.git(&["push", "-q", "origin", "refs/heads/feature"]);
        assert_eq!(count(Some("feature")).await, 0);
    }

    #[tokio::test]
    async fn real_git_keeps_work_whose_lines_changed_since() {
        let worktrees = real_worktrees();
        let (clone, _origin) = squash_merged("rewritten");
        clone.git(&["checkout", "-q", "main"]);
        clone.write("notes.txt", "rewritten\none again\ntwo\nthree again\n");
        clone.commit("rewrites");
        clone.git(&["push", "-q", "origin", "main"]);
        clone.git(&["checkout", "-q", "feature"]);
        let path = clone.path();
        let count = worktrees.count_local_only_commits(&path, None, None).await;
        assert_eq!(count.unwrap(), 2);
    }

    #[tokio::test]
    async fn work_up_to_the_head_of_the_pull_request_is_safe() {
        let worktrees = real_worktrees();
        let repository = Repository::new();
        repository.commit_file("initial");
        repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        repository.git(&["checkout", "-q", "-b", "feature"]);
        repository.commit_file("first");
        let head = repository.commit_file("second");
        let path = repository.path();
        let count = async |heads: &[&str]| {
            let context = PrMergeContext {
                head_shas: heads.iter().map(|sha| (*sha).to_owned()).collect(),
                ..PrMergeContext::default()
            };
            worktrees
                .count_local_only_commits(&path, Some(&context), None)
                .await
                .unwrap()
        };
        assert_eq!(count(&[]).await, 2);
        assert_eq!(count(&[&head]).await, 0);
        assert_eq!(count(&[&head[..12]]).await, 0);
        assert_eq!(count(&[&"f".repeat(40), "--all"]).await, 2);
        repository.commit_file("third");
        assert_eq!(count(&[&head]).await, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_five_seconds_for_the_state_of_a_pull_request() {
        let host = ScriptedRemote::playing(|line| Checkout::default().answer(line));
        let fake = fake_worktrees_at_host(&host);
        fake.pull_requests.set(42.0, PRState::Merged);
        fake.pull_requests
            .hangs
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let folder = fake.host_folder("repo");
        let started_at = tokio::time::Instant::now();
        let context = pull_request(42.0, PRState::Open);
        let count = fake
            .worktrees
            .count_local_only_commits(&folder, Some(&context), None)
            .await;
        assert_eq!(count.unwrap(), 2);
        assert_eq!(started_at.elapsed().as_secs(), 5);
    }

    /// The commits of a pull request that nobody could look up are not commits that are not there.
    #[tokio::test]
    async fn a_host_that_goes_away_during_the_count_is_an_error() {
        let host = ScriptedRemote::playing(|line| {
            if line.starts_with("rev-parse") {
                Said::Down("host is down")
            } else {
                Checkout::default().answer(line)
            }
        });
        let fake = fake_worktrees_at_host(&host);
        let folder = fake.host_folder("repo");
        let context = PrMergeContext {
            head_shas: vec!["a".repeat(40)],
            ..PrMergeContext::default()
        };
        let count = fake
            .worktrees
            .count_local_only_commits(&folder, Some(&context), None)
            .await;
        assert_eq!(count.unwrap_err().to_string(), "host is down");
    }
}
