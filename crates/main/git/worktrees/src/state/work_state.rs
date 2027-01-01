//! `work-state.ts`: what a checkout has to commit and to push, and where a push goes.
//!
//! It never fetches. A commit counts as pushed when any remote branch has it, whatever that branch is called:
//! a task's branch follows the base it was cut from, and agents push under other names.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use indexmap::IndexSet;
use kangentic_git_core::GitError;
use kangentic_git_core::history::base_ref::is_option_shaped_ref;
use kangentic_git_core::history::branch_adds_nothing::ReadGit;
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use kangentic_git_core::worktree::worktree_head::is_sha_shaped;
use kangentic_shared_domain::js;
use kangentic_shared_types::{GitWorkPrHead, GitWorkState, GitWorkStateInput, PRCreateBlock};

use crate::git::git_remotes::GitRemote;
use crate::state::worktree_porcelain::lines;
use crate::worktrees::Worktrees;

/// The original's 20 s. The tests run real git beside hundreds of others, where one status has taken longer than
/// that on a busy computer, so they wait longer.
const READ_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 120 } else { 20 });

/// More than any checkout prints. Cut short, it would read as fewer files.
const STATUS_LISTING_MAX_CHARS: usize = 256 * 1024 * 1024;

/// `CreatePullRequestAvailability`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CreatePullRequestAvailability {
    /// The host of the first remote makes pull requests.
    pub can_create: bool,
    /// Why it cannot make one now.
    pub blocked: Option<PRCreateBlock>,
}

/// Where the head of a fork's pull request is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestHeadLocation {
    /// A remote of this checkout has it.
    Remote(String),
    /// No remote has it, and this is its address.
    Url(String),
}

/// `PorcelainStatus`: what `git status --porcelain=v2 --branch -z` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PorcelainStatus {
    /// `None` when no branch is checked out.
    pub branch: Option<String>,
    /// False before the first commit.
    pub has_commit: bool,
    /// The branch it follows, only when that exists.
    pub upstream: Option<String>,
    /// Every changed file.
    pub uncommitted_file_count: u32,
    /// Those with something staged.
    pub staged_file_count: u32,
    /// Those with a conflict.
    pub conflicted_file_count: u32,
}

/// `parsePorcelainStatus(output)`
#[must_use]
pub fn parse_porcelain_status(output: &str) -> PorcelainStatus {
    let mut status = PorcelainStatus {
        branch: None,
        has_commit: true,
        upstream: None,
        uncommitted_file_count: 0,
        staged_file_count: 0,
        conflicted_file_count: 0,
    };
    let mut named_upstream = None;
    let mut records = output.split('\0');
    while let Some(record) = records.next() {
        if let Some(id) = record.strip_prefix("# branch.oid ") {
            status.has_commit = id != "(initial)";
        } else if let Some(head) = record.strip_prefix("# branch.head ") {
            status.branch = (head != "(detached)").then(|| head.to_owned());
        } else if let Some(upstream) = record.strip_prefix("# branch.upstream ") {
            named_upstream = Some(upstream.to_owned());
        } else if record.starts_with("# branch.ab ") {
            // Printed only when that branch exists.
            status.upstream.clone_from(&named_upstream);
        } else if record.starts_with("1 ") || record.starts_with("2 ") {
            status.uncommitted_file_count += 1;
            if record.as_bytes().get(2) != Some(&b'.') {
                status.staged_file_count += 1;
            }
            // The old path of a renamed file is a record of its own.
            if record.starts_with("2 ") {
                records.next();
            }
        } else if record.starts_with("u ") {
            status.uncommitted_file_count += 1;
            status.conflicted_file_count += 1;
        } else if record.starts_with("? ") {
            status.uncommitted_file_count += 1;
        }
    }
    status
}

/// `GitWorkDetail`: the state, and what a push has to know besides.
#[derive(Debug, Clone, PartialEq)]
pub struct GitWorkDetail {
    /// What the window shows.
    pub state: GitWorkState,
    /// The remote a push goes to.
    pub push_remote: Option<String>,
    /// The address a push goes to when no remote has it.
    pub push_url: Option<String>,
    /// The head of a fork's pull request, when the host named one.
    pub pull_request_head_sha: Option<String>,
}

/// `ForkTarget`: where the work on a fork's pull request goes.
struct ForkTarget {
    repository: String,
    branch: Option<String>,
    remote: Option<String>,
    url: Option<String>,
}

/// Where a push goes.
#[derive(Default)]
struct PushTarget {
    remote: Option<String>,
    branch: Option<String>,
}

fn filled(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

/// The first remote, which is `origin` when there is one.
fn primary_of(remotes: &[GitRemote]) -> Option<String> {
    remotes.first().map(|remote| remote.name.clone())
}

fn parse_count(output: Option<&str>) -> u32 {
    output
        .and_then(|output| js::trim(output).parse().ok())
        .unwrap_or(0)
}

/// `origin/feature/x` as its remote and its branch. `None` for a branch of this repository.
fn split_upstream(upstream: &str, remotes: &[GitRemote]) -> Option<(String, String)> {
    let owned = remotes.iter().filter_map(|remote| {
        let branch = upstream.strip_prefix(&remote.name)?.strip_prefix('/')?;
        Some((remote.name.clone(), branch.to_owned()))
    });
    // A remote's name can begin with another's.
    owned.max_by_key(|(remote, _)| remote.len())
}

/// Whether a base is this branch of this remote: `main`, or `origin/main`.
fn names_branch(base: Option<&str>, remote: &str, branch: &str) -> bool {
    base.is_some_and(|base| base == branch || base == format!("{remote}/{branch}"))
}

impl Worktrees {
    async fn read_work(
        &self,
        directory: &str,
        args: &[impl AsRef<str>],
        max_output_chars: Option<usize>,
    ) -> Result<String, GitError> {
        let mut options = GitSpawnOptions::within(READ_TIMEOUT);
        options.max_output_chars = max_output_chars.unwrap_or(options.max_output_chars);
        let run = self.git().run_git_with_timeout(directory, args, options);
        Ok(run.await?.stdout)
    }

    /// `None` when git refused, as for a branch that does not exist. A computer that did not answer is an error.
    async fn try_read_work(
        &self,
        directory: &str,
        args: &[impl AsRef<str>],
    ) -> Result<Option<String>, GitError> {
        match self.read_work(directory, args, None).await {
            Ok(output) => Ok(Some(output)),
            Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
            Err(_) => Ok(None),
        }
    }

    /// The whole id of a commit this checkout has.
    async fn commit_in_checkout(
        &self,
        directory: &str,
        sha: Option<&String>,
    ) -> Result<Option<String>, GitError> {
        let Some(sha) = sha.filter(|sha| is_sha_shaped(sha)) else {
            return Ok(None);
        };
        let commit = format!("{sha}^{{commit}}");
        let args = ["rev-parse", "--verify", "--quiet", &commit];
        let full = self.try_read_work(directory, &args).await?;
        let full = full.map(|full| js::trim(&full).to_owned());
        Ok(full.filter(|full| is_sha_shaped(full)))
    }

    async fn read_fork_target(
        &self,
        directory: &str,
        head: Option<&GitWorkPrHead>,
    ) -> Option<ForkTarget> {
        let head = head?;
        let repository = filled(head.repository.as_ref())?;
        let pull_requests = &self.parts().pull_requests;
        let (remote, url) = match pull_requests.head_location(directory, repository).await {
            Some(PullRequestHeadLocation::Remote(remote)) => (Some(remote), None),
            Some(PullRequestHeadLocation::Url(url)) => (None, Some(url)),
            None => (None, None),
        };
        Some(ForkTarget {
            repository: repository.to_owned(),
            branch: head.branch.clone(),
            remote,
            url,
        })
    }

    async fn read_push_target(
        &self,
        directory: &str,
        input: &GitWorkStateInput,
        status: &PorcelainStatus,
        remotes: &[GitRemote],
        on_base_branch: bool,
    ) -> Result<PushTarget, GitError> {
        let remote = primary_of(remotes);
        let (Some(primary), Some(own_name)) = (&remote, &status.branch) else {
            return Ok(PushTarget {
                remote,
                branch: None,
            });
        };
        let cut_from = input.cut_from_branch.as_ref().and_then(Option::as_deref);
        // Both, because a worktree still follows the branch it was cut from after its task got another base.
        let is_base = |remote: &str, branch: &str| {
            names_branch(Some(&input.base_branch), remote, branch)
                || names_branch(cut_from, remote, branch)
        };
        let upstream = status.upstream.as_deref();
        if let Some((remote, branch)) =
            upstream.and_then(|upstream| split_upstream(upstream, remotes))
            && (on_base_branch || !is_base(&remote, &branch))
        {
            return Ok(PushTarget {
                remote: Some(remote),
                branch: Some(branch),
            });
        }
        let pushed = filled(input.pushed_branch.as_ref().and_then(Option::as_ref));
        let names: Vec<&str> = [pushed, Some(own_name.as_str())]
            .into_iter()
            .flatten()
            .filter(|name| !name.is_empty() && !is_option_shaped_ref(name))
            .filter(|name| on_base_branch || !is_base(primary, name))
            .collect();
        if names.is_empty() {
            return Ok(PushTarget {
                remote,
                branch: None,
            });
        }
        let reference_of = |name: &str| format!("refs/remotes/{primary}/{name}");
        let mut args = vec!["for-each-ref".to_owned(), "--format=%(refname)".to_owned()];
        args.extend(names.iter().map(|name| reference_of(name)));
        let output = self
            .try_read_work(directory, &args)
            .await?
            .unwrap_or_default();
        // Git also lists everything under a name.
        let published = names
            .iter()
            .find(|name| lines(&output).any(|line| line == reference_of(name)));
        let branch = published.map(|name| (*name).to_owned());
        Ok(PushTarget { remote, branch })
    }

    async fn count_ahead_of_base(
        &self,
        directory: &str,
        base_branch: &str,
    ) -> Result<u32, GitError> {
        if is_option_shaped_ref(base_branch) {
            return Ok(0);
        }
        for base in [format!("origin/{base_branch}"), base_branch.to_owned()] {
            let range = format!("{base}..HEAD");
            let args = ["rev-list", "--count", &range];
            if let Some(count) = self.try_read_work(directory, &args).await? {
                return Ok(parse_count(Some(&count)));
            }
        }
        Ok(0)
    }

    /// `readGitWorkDetail(input)`
    ///
    /// # Errors
    /// When git cannot read the folder, or the project's computer did not answer.
    pub async fn read_git_work_detail(
        &self,
        input: &GitWorkStateInput,
    ) -> Result<GitWorkDetail, GitError> {
        let directory = input
            .worktree_path
            .as_deref()
            .unwrap_or(&input.project_path);
        let args = [
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
        ];
        let listing = self
            .read_work(directory, &args, Some(STATUS_LISTING_MAX_CHARS))
            .await?;
        let status = parse_porcelain_status(&listing);
        let remotes = self.read_remotes(directory).await.unwrap_or_default();
        let base_branch = input.base_branch.as_str();
        let on_base_branch = status.branch.as_deref().is_some_and(|branch| {
            branch == base_branch
                || remotes
                    .iter()
                    .any(|remote| names_branch(Some(base_branch), &remote.name, branch))
        });
        let head = input.pr_head.as_ref().and_then(Option::as_ref);
        // A push to an address moves no remote branch, so the head of the pull request is asked for itself.
        let known = |sha: Option<&String>| {
            let sha = sha.filter(|_| status.has_commit).cloned();
            async move { self.commit_in_checkout(directory, sha.as_ref()).await }
        };
        let (head_sha, head_local_sha, fork) = tokio::try_join!(
            known(head.and_then(|head| head.sha.as_ref())),
            known(head.and_then(|head| head.local_sha.as_ref())),
            async { Ok(self.read_fork_target(directory, head).await) },
        )?;

        let unpushed = async {
            // No remote branch may have the commits of a merged pull request once its branch is gone.
            if !status.has_commit || remotes.is_empty() || input.pr_merged == Some(true) {
                return Ok(None);
            }
            let pushed_heads: IndexSet<&str> = [&head_sha, &head_local_sha]
                .into_iter()
                .filter_map(Option::as_deref)
                .collect();
            let mut args = vec!["rev-list", "--count", "HEAD", "--not", "--remotes"];
            args.extend(pushed_heads);
            self.try_read_work(directory, &args).await
        };
        let ahead_of_base = async {
            if status.has_commit && !on_base_branch {
                self.count_ahead_of_base(directory, base_branch).await
            } else {
                Ok(0)
            }
        };
        let own_target = async {
            if status.has_commit && fork.is_none() {
                self.read_push_target(directory, input, &status, &remotes, on_base_branch)
                    .await
            } else {
                Ok(PushTarget {
                    remote: primary_of(&remotes),
                    branch: None,
                })
            }
        };
        let availability = async {
            // The original makes no pull request for a project on another computer yet.
            Ok(if self.git().remote_git_runner_for(directory).is_some() {
                CreatePullRequestAvailability::default()
            } else {
                let pull_requests = &self.parts().pull_requests;
                pull_requests.create_availability(directory).await
            })
        };
        let (unpushed, ahead_of_base_count, own_target, availability) =
            tokio::try_join!(unpushed, ahead_of_base, own_target, availability)?;

        let unpushed_commit_count = parse_count(unpushed.as_deref());
        let has_commits_to_offer = unpushed_commit_count > 0 || ahead_of_base_count > 0;
        let adds_nothing_to_base = status.has_commit
            && !on_base_branch
            && has_commits_to_offer
            && self.adds_nothing(directory, base_branch).await?;

        let is_fork = fork.is_some();
        let mut detail = GitWorkDetail {
            state: GitWorkState {
                branch: status.branch,
                on_base_branch,
                uncommitted_file_count: status.uncommitted_file_count.into(),
                staged_file_count: status.staged_file_count.into(),
                conflicted_file_count: status.conflicted_file_count.into(),
                unpushed_commit_count: unpushed_commit_count.into(),
                ahead_of_base_count: ahead_of_base_count.into(),
                adds_nothing_to_base,
                has_remote: !remotes.is_empty(),
                push_target: own_target.branch,
                push_repository: None,
                push_blocked_by: None,
                pull_request_ahead: false,
                can_create_pull_request: false,
                create_pull_request_blocked: None,
            },
            push_remote: own_target.remote,
            push_url: None,
            pull_request_head_sha: None,
        };
        if let (Some(fork), Some(head)) = (fork, head) {
            aim_at_fork(&mut detail, fork, head, head_sha.is_some());
        }
        // One is made on the first remote, and a fork's branch has one already.
        if !is_fork && availability.can_create && detail.push_remote == primary_of(&remotes) {
            detail.state.can_create_pull_request = true;
            detail.state.create_pull_request_blocked = availability.blocked;
        }
        Ok(detail)
    }

    async fn adds_nothing(&self, directory: &str, base_branch: &str) -> Result<bool, GitError> {
        let (worktrees, directory) = (self.clone(), directory.to_owned());
        let read_git: ReadGit = Arc::new(move |args: Vec<String>| {
            let (worktrees, directory) = (worktrees.clone(), directory.clone());
            Box::pin(async move { worktrees.try_read_work(&directory, &args).await })
                as BoxFuture<'static, _>
        });
        self.git()
            .branch_adds_nothing(read_git, base_branch, "HEAD")
            .await
    }

    /// `readGitWorkState(input)`: `None` when git cannot read the folder.
    ///
    /// # Errors
    /// When the project's computer did not answer.
    pub async fn read_git_work_state(
        &self,
        input: &GitWorkStateInput,
    ) -> Result<Option<GitWorkState>, GitError> {
        match self.read_git_work_detail(input).await {
            Ok(detail) => Ok(Some(detail.state)),
            Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
            Err(_) => Ok(None),
        }
    }
}

/// The work on a fork's pull request goes to the fork, never to origin. Without a way there nothing is offered.
fn aim_at_fork(detail: &mut GitWorkDetail, fork: ForkTarget, head: &GitWorkPrHead, has_head: bool) {
    let state = &mut detail.state;
    let is_reachable = fork.remote.is_some() || fork.url.is_some();
    state.push_target = fork.branch.filter(|_| is_reachable);
    if fork.remote.is_none() {
        if head.maintainer_can_push == Some(false) {
            let owner = fork.repository.split('/').next().unwrap_or_default();
            state.push_blocked_by = Some(owner.to_owned()).filter(|owner| !owner.is_empty());
        }
        state.push_repository = Some(fork.repository);
        detail.push_url = fork.url;
    }
    detail.push_remote = fork.remote;
    detail.pull_request_head_sha = head.sha.clone().filter(|sha| is_sha_shaped(sha));
    state.pull_request_ahead = detail.pull_request_head_sha.is_some()
        && is_reachable
        && state.branch.is_some()
        && !has_head;
}

/// The cases of `tests/unit/git-work-state.test.ts` and `git-work-state-remotes.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FakeWorktrees, FaultyDisk, Repository, Said, ScriptedRemote, fake_worktrees,
        fake_worktrees_at_host,
    };
    use kangentic_shared_types::PRCreateBlockKind;

    struct Checkout {
        /// Its folder goes when this does.
        _origin: Repository,
        checkout: Repository,
        fake: FakeWorktrees,
    }

    impl Checkout {
        /// On a branch cut from `origin/main`, which it follows.
        fn new() -> Self {
            let origin = Repository::new_bare();
            let checkout = Repository::new();
            checkout.write("base", "base");
            checkout.commit("base");
            checkout.git(&["remote", "add", "origin", &origin.path()]);
            checkout.git(&["push", "-q", "-u", "origin", "main"]);
            checkout.git(&["checkout", "-q", "-b", "task-branch", "origin/main"]);
            Self {
                _origin: origin,
                checkout,
                fake: fake_worktrees(FaultyDisk::default()),
            }
        }

        fn git(&self, args: &[&str]) -> String {
            self.checkout.git(args).trim().to_owned()
        }

        fn input(&self) -> GitWorkStateInput {
            GitWorkStateInput {
                worktree_path: None,
                project_path: self.checkout.path(),
                base_branch: "main".to_owned(),
                cut_from_branch: None,
                pushed_branch: None,
                pr_merged: None,
                pr_head: None,
            }
        }

        async fn read_with(&self, change: impl FnOnce(&mut GitWorkStateInput)) -> GitWorkDetail {
            let mut input = self.input();
            change(&mut input);
            // The tests add remotes as they go.
            self.fake.worktrees.invalidate_remote_urls_cache(None);
            self.fake
                .worktrees
                .read_git_work_detail(&input)
                .await
                .unwrap()
        }

        async fn read(&self) -> GitWorkDetail {
            self.read_with(|_| {}).await
        }

        async fn read_on(&self, base: &str) -> GitWorkDetail {
            self.read_with(|input| input.base_branch = base.to_owned())
                .await
        }

        async fn read_pushed(&self, branch: &str) -> Option<String> {
            let detail =
                self.read_with(|input| input.pushed_branch = Some(Some(branch.to_owned())));
            detail.await.state.push_target
        }

        /// Lands these files on origin's `main` as one commit, and another commit after it.
        fn squash_onto_main(&self, names: &[&str], later: &str) {
            self.git(&["checkout", "-q", "main"]);
            for name in names {
                self.checkout.write(&format!("{name}.txt"), name);
            }
            self.checkout.commit("Squash");
            self.checkout.commit_file(later);
            self.git(&["push", "-q", "origin", "main"]);
            self.git(&["checkout", "-q", "task-branch"]);
        }
    }

    /// Unpushed, and ahead of the base.
    fn commits(detail: &GitWorkDetail) -> (f64, f64) {
        let state = &detail.state;
        (
            state.unpushed_commit_count.get(),
            state.ahead_of_base_count.get(),
        )
    }

    /// Changed, staged, and with a conflict.
    fn files(detail: &GitWorkDetail) -> (f64, f64, f64) {
        let state = &detail.state;
        let count = [
            state.uncommitted_file_count,
            state.staged_file_count,
            state.conflicted_file_count,
        ];
        count.map(|count| count.get()).into()
    }

    #[test]
    fn a_renamed_file_is_one_and_an_upstream_that_is_gone_is_none() {
        let gone = "# branch.oid abc\0# branch.head topic\0# branch.upstream origin/topic\0\
                    2 R. N... 100644 100644 100644 a b R100 new.txt\0? not-a-file.txt\0";
        let status = parse_porcelain_status(gone);
        assert_eq!(
            (status.uncommitted_file_count, status.staged_file_count),
            (1, 1)
        );
        assert_eq!(
            (status.upstream, status.branch.as_deref()),
            (None, Some("topic"))
        );
    }

    #[tokio::test]
    async fn counts_the_changed_files() {
        let fixture = Checkout::new();
        let fresh = fixture.read().await;
        assert_eq!(
            (files(&fresh), commits(&fresh)),
            ((0.0, 0.0, 0.0), (0.0, 0.0))
        );
        assert_eq!(fresh.state.branch.as_deref(), Some("task-branch"));
        assert!(!fresh.state.on_base_branch && fresh.state.has_remote);
        assert_eq!(
            (fresh.push_remote.as_deref(), fresh.state.push_target),
            (Some("origin"), None)
        );

        fixture.checkout.write("staged.txt", "a");
        fixture.git(&["add", "staged.txt"]);
        fixture.checkout.write("base", "edited");
        fixture.checkout.write("new/one.txt", "a");
        fixture.checkout.write("new/two.txt", "a");
        assert_eq!(files(&fixture.read().await), (4.0, 1.0, 0.0));
    }

    /// The listing is past the million characters that other output is cut at.
    #[tokio::test]
    async fn counts_every_file_of_a_long_listing() {
        let fixture = Checkout::new();
        let long_name = "n".repeat(110);
        fixture.checkout.make_folder("vendor");
        for number in 0..9_000 {
            let path = fixture
                .checkout
                .at(&format!("vendor/{long_name}-{number:05}"));
            std::fs::File::create(path).unwrap();
        }
        assert_eq!(files(&fixture.read().await).0, 9_000.0);
    }

    #[tokio::test]
    async fn counts_a_conflict() {
        let fixture = Checkout::new();
        fixture.git(&["checkout", "-q", "-b", "other"]);
        fixture.checkout.write("base", "theirs");
        fixture.checkout.commit("theirs");
        fixture.git(&["checkout", "-q", "task-branch"]);
        fixture.checkout.write("base", "ours");
        fixture.checkout.commit("ours");
        let merge = std::process::Command::new("git")
            .args(["merge", "-q", "other"])
            .current_dir(fixture.checkout.path())
            .output();
        assert!(!merge.unwrap().status.success());
        assert_eq!(files(&fixture.read().await), (1.0, 0.0, 1.0));
    }

    #[tokio::test]
    async fn a_commit_is_pushed_under_any_name() {
        let fixture = Checkout::new();
        fixture.checkout.commit_file("one");
        fixture.checkout.commit_file("two");
        let local = fixture.read().await;
        assert_eq!(
            (commits(&local), local.state.push_target),
            ((2.0, 2.0), None)
        );
        fixture.git(&["push", "-q", "origin", "HEAD:feature/renamed"]);
        assert_eq!(commits(&fixture.read().await), (0.0, 2.0));
        assert_eq!(
            fixture.read_pushed("feature/renamed").await.as_deref(),
            Some("feature/renamed")
        );
        fixture.checkout.commit_file("three");
        assert_eq!(commits(&fixture.read().await), (1.0, 3.0));
        // No remote branch may have what a merged pull request had.
        let merged = fixture
            .read_with(|input| input.pr_merged = Some(true))
            .await;
        assert_eq!(commits(&merged).0, 0.0);
    }

    #[tokio::test]
    async fn finds_the_branch_a_push_goes_to() {
        let fixture = Checkout::new();
        let target = async || fixture.read().await.state.push_target;
        fixture.checkout.commit_file("one");
        // A branch under the name is not the name.
        fixture.git(&["push", "-q", "origin", "HEAD:other-branch/child"]);
        assert_eq!(fixture.read_pushed("other-branch").await, None);
        // The base is not where it was published.
        assert_eq!(fixture.read_pushed("main").await, None);
        fixture.git(&["push", "-q", "origin", "HEAD:task-branch"]);
        assert_eq!(target().await.as_deref(), Some("task-branch"));
        fixture.git(&["update-ref", "refs/remotes/origin/-evil", "HEAD"]);
        assert_eq!(
            fixture.read_pushed("-evil").await.as_deref(),
            Some("task-branch")
        );
        fixture.git(&["push", "-q", "origin", "HEAD:renamed"]);
        assert_eq!(
            fixture.read_pushed("renamed").await.as_deref(),
            Some("renamed")
        );
        fixture.git(&["push", "-q", "-u", "origin", "HEAD:elsewhere"]);
        assert_eq!(target().await.as_deref(), Some("elsewhere"));

        fixture.git(&["push", "-q", "origin", "main:develop"]);
        fixture.git(&["checkout", "-q", "-b", "cut-from-develop", "origin/develop"]);
        let cut =
            fixture.read_with(|input| input.cut_from_branch = Some(Some("develop".to_owned())));
        assert_eq!(cut.await.state.push_target, None);
    }

    #[tokio::test]
    async fn the_name_of_a_remote_can_begin_with_another() {
        let fixture = Checkout::new();
        let fork = Repository::new_bare();
        fixture.git(&["config", "remote.origin/fork.url", &fork.path()]);
        let fetch = "+refs/heads/*:refs/remotes/origin/fork/*";
        fixture.git(&["config", "remote.origin/fork.fetch", fetch]);
        fixture.git(&["push", "-q", "-u", "origin/fork", "HEAD:topic"]);
        let detail = fixture.read().await;
        assert_eq!(detail.push_remote.as_deref(), Some("origin/fork"));
        assert_eq!(detail.state.push_target.as_deref(), Some("topic"));
    }

    #[tokio::test]
    async fn counts_from_the_base_of_origin_and_then_from_the_one_here() {
        let fixture = Checkout::new();
        fixture.git(&["branch", "local-only", "main"]);
        fixture.git(&["branch", "stale", "main"]);
        fixture.checkout.commit_file("one");
        fixture.git(&["push", "-q", "origin", "HEAD:stale"]);
        fixture.checkout.commit_file("two");
        assert_eq!(commits(&fixture.read_on("local-only").await).1, 2.0);
        assert_eq!(commits(&fixture.read_on("stale").await).1, 1.0);
        for base in ["no-such-base", "--output=x"] {
            let detail = fixture.read_on(base).await;
            assert_eq!(
                (commits(&detail).1, detail.state.adds_nothing_to_base),
                (0.0, false)
            );
        }
    }

    #[tokio::test]
    async fn reads_the_base_branch_itself() {
        let fixture = Checkout::new();
        let tracked = fixture.read_on("origin/main").await;
        assert_eq!(
            (tracked.state.on_base_branch, tracked.state.push_target),
            (false, None)
        );
        fixture.git(&["checkout", "-q", "main"]);
        fixture.checkout.commit_file("temporary");
        for base in ["main", "origin/main"] {
            let detail = fixture.read_on(base).await;
            assert!(detail.state.on_base_branch);
            assert_eq!(commits(&detail), (1.0, 0.0));
            assert_eq!(detail.state.push_target.as_deref(), Some("main"));
        }
        // Its content is the base's again, and it still has two commits to push.
        fixture.git(&["revert", "--no-edit", "HEAD"]);
        let reverted = fixture.read().await;
        assert_eq!(
            (commits(&reverted).0, reverted.state.adds_nothing_to_base),
            (2.0, false)
        );
    }

    #[tokio::test]
    async fn a_branch_whose_work_is_in_the_base_adds_nothing() {
        let fixture = Checkout::new();
        fixture.checkout.commit_file("one");
        assert!(!fixture.read().await.state.adds_nothing_to_base);
        fixture.squash_onto_main(&["one"], "later");
        let squashed = fixture.read().await;
        assert_eq!(
            (commits(&squashed), squashed.state.adds_nothing_to_base),
            ((1.0, 1.0), true)
        );
        fixture.git(&["merge", "-q", "--no-edit", "origin/main"]);
        assert!(fixture.read().await.state.adds_nothing_to_base);
        fixture.checkout.commit_file("fresh");
        assert!(!fixture.read().await.state.adds_nothing_to_base);
    }

    #[tokio::test]
    async fn reads_a_checkout_without_a_branch_a_remote_or_a_commit() {
        let fixture = Checkout::new();
        fixture.checkout.commit_file("one");
        fixture.git(&["checkout", "-q", "--detach"]);
        let detached = fixture.read().await;
        assert_eq!(
            (detached.state.branch, detached.state.push_target),
            (None, None)
        );
        fixture.git(&["checkout", "-q", "task-branch"]);
        fixture.git(&["remote", "remove", "origin"]);
        let alone = fixture.read().await;
        assert!(!alone.state.has_remote);
        assert_eq!(
            (
                commits(&alone).0,
                alone.push_remote,
                alone.state.push_target
            ),
            (0.0, None, None)
        );

        let empty = Repository::new();
        empty.write("file.txt", "a");
        let unborn = fixture
            .read_with(|input| input.project_path = empty.path())
            .await;
        assert_eq!(unborn.state.branch.as_deref(), Some("main"));
        assert_eq!((files(&unborn).0, commits(&unborn)), (1.0, (0.0, 0.0)));

        let plain = crate::test_support::TempFolder::new();
        let input = GitWorkStateInput {
            project_path: plain.path(),
            ..fixture.input()
        };
        assert_eq!(
            fixture
                .fake
                .worktrees
                .read_git_work_state(&input)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn offers_a_pull_request_only_on_the_first_remote() {
        let fixture = Checkout::new();
        let block = PRCreateBlock {
            kind: PRCreateBlockKind::SignInReadOnly,
            provider: "GitLab".to_owned(),
        };
        fixture.checkout.commit_file("one");
        assert!(!fixture.read().await.state.can_create_pull_request);
        fixture
            .fake
            .pull_requests
            .set_availability(CreatePullRequestAvailability {
                can_create: true,
                blocked: Some(block.clone()),
            });
        let offer = async || {
            let detail = fixture.read().await;
            let state = detail.state;
            (
                detail.push_remote,
                state.can_create_pull_request,
                state.create_pull_request_blocked,
            )
        };
        assert_eq!(
            offer().await,
            (Some("origin".to_owned()), true, Some(block))
        );
        let fork = Repository::new_bare();
        fixture.git(&["remote", "add", "fork", &fork.path()]);
        fixture.git(&["push", "-q", "-u", "fork", "HEAD:topic"]);
        assert_eq!(offer().await, (Some("fork".to_owned()), false, None));
    }

    /// A checkout whose commit `one` is on the branch `contrib` of a fork, reached by its address.
    struct Forked {
        checkout: Checkout,
        fork: Repository,
        head: String,
    }

    impl Forked {
        fn new() -> Self {
            let checkout = Checkout::new();
            let fork = Repository::new_bare();
            let head = checkout.checkout.commit_file("one");
            checkout.git(&["push", "-q", &fork.path(), "HEAD:refs/heads/contrib"]);
            let forked = Self {
                checkout,
                fork,
                head,
            };
            forked.locate(Some(PullRequestHeadLocation::Url(forked.fork.path())));
            forked
        }

        fn locate(&self, location: Option<PullRequestHeadLocation>) {
            self.checkout.fake.pull_requests.set_head_location(location);
        }

        async fn read_with(&self, change: impl FnOnce(&mut GitWorkPrHead)) -> GitWorkDetail {
            let mut head = GitWorkPrHead {
                sha: Some(self.head.clone()),
                local_sha: None,
                branch: Some("contrib".to_owned()),
                repository: Some("contributor/repo".to_owned()),
                maintainer_can_push: None,
            };
            change(&mut head);
            self.checkout
                .read_with(|input| input.pr_head = Some(Some(head)))
                .await
        }

        /// A commit this checkout has never seen.
        fn contributor_pushes(&self) -> String {
            let contributor = self.fork.clone_here();
            contributor.git(&["checkout", "-q", "contrib"]);
            let newer = contributor.commit_file("theirs");
            contributor.git(&["push", "-q", "origin", "contrib"]);
            newer
        }
    }

    #[tokio::test]
    async fn work_on_the_pull_request_of_a_fork_goes_to_the_fork() {
        let forked = Forked::new();
        let availability = CreatePullRequestAvailability {
            can_create: true,
            blocked: None,
        };
        forked
            .checkout
            .fake
            .pull_requests
            .set_availability(availability);
        let detail = forked.read_with(|_| {}).await;
        assert_eq!(commits(&detail).0, 0.0);
        assert_eq!(detail.push_url, Some(forked.fork.path()));
        assert_eq!(
            (detail.push_remote, detail.state.push_blocked_by),
            (None, None)
        );
        assert_eq!(detail.state.push_target.as_deref(), Some("contrib"));
        assert_eq!(
            detail.state.push_repository.as_deref(),
            Some("contributor/repo")
        );
        assert!(!detail.state.pull_request_ahead && !detail.state.can_create_pull_request);
        forked.checkout.checkout.commit_file("two");
        assert_eq!(commits(&forked.read_with(|_| {}).await).0, 1.0);

        for (repository, owner) in [
            ("contributor/repo", "contributor"),
            ("contoso/project/repo", "contoso"),
        ] {
            let closed = forked.read_with(|head| {
                head.repository = Some(repository.to_owned());
                head.maintainer_can_push = Some(false);
            });
            assert_eq!(closed.await.state.push_blocked_by.as_deref(), Some(owner));
        }

        forked
            .checkout
            .git(&["remote", "add", "contributor", &forked.fork.path()]);
        forked.locate(Some(PullRequestHeadLocation::Remote(
            "contributor".to_owned(),
        )));
        let own = forked
            .read_with(|head| head.maintainer_can_push = Some(false))
            .await;
        assert_eq!(own.push_remote.as_deref(), Some("contributor"));
        assert_eq!(own.state.push_target.as_deref(), Some("contrib"));
        let address = (
            own.push_url,
            own.state.push_repository,
            own.state.push_blocked_by,
        );
        assert_eq!(address, (None, None, None));
    }

    #[tokio::test]
    async fn sees_the_newer_commits_of_a_fork() {
        let forked = Forked::new();
        let newer = forked.contributor_pushes();
        let read = async |repository: Option<&str>| {
            let detail = forked.read_with(|head| {
                head.sha = Some(newer.clone());
                head.local_sha = Some(forked.head.clone());
                head.repository = repository.map(str::to_owned);
            });
            detail.await
        };
        let detail = read(Some("contributor/repo")).await;
        assert!(detail.state.pull_request_ahead);
        assert_eq!(detail.pull_request_head_sha.as_ref(), Some(&newer));
        // The head it has seen is pushed still.
        assert_eq!(commits(&detail).0, 0.0);
        let same_repository = read(None).await;
        assert!(!same_repository.state.pull_request_ahead);
        assert_eq!(
            (
                same_repository.pull_request_head_sha,
                same_repository.push_url
            ),
            (None, None)
        );
        forked.locate(None);
        let unreachable = read(Some("contributor/repo")).await;
        assert!(!unreachable.state.pull_request_ahead);
        assert_eq!(
            (unreachable.state.push_target, unreachable.push_remote),
            (None, None)
        );
        assert_eq!(
            unreachable.state.push_repository.as_deref(),
            Some("contributor/repo")
        );
        forked.locate(Some(PullRequestHeadLocation::Url(forked.fork.path())));
        forked.checkout.git(&["checkout", "-q", "--detach"]);
        assert!(
            !read(Some("contributor/repo"))
                .await
                .state
                .pull_request_ahead
        );
    }

    #[tokio::test]
    async fn another_computer_that_does_not_answer_is_no_empty_checkout() {
        let is_down = |down: bool| {
            ScriptedRemote::playing(move |line| match line.split(' ').next() {
                Some("--no-optional-locks") if !down => {
                    Said::Prints("# branch.head topic\0".to_owned())
                }
                _ if down => Said::Down("host is down"),
                _ => Said::Refuses,
            })
        };
        for (down, branch) in [(false, Some("topic")), (true, None)] {
            let fake = fake_worktrees_at_host(&is_down(down));
            fake.pull_requests
                .set_availability(CreatePullRequestAvailability {
                    can_create: true,
                    blocked: None,
                });
            let input = GitWorkStateInput {
                project_path: fake.host_folder("repo"),
                ..Checkout::new().input()
            };
            let read = fake.worktrees.read_git_work_state(&input).await;
            match branch {
                Some(branch) => {
                    let state = read.unwrap().unwrap();
                    assert_eq!(state.branch.as_deref(), Some(branch));
                    assert!(!state.can_create_pull_request);
                }
                None => assert_eq!(read.unwrap_err().to_string(), "host is down"),
            }
        }
    }

    #[tokio::test]
    async fn a_computer_that_goes_away_after_the_status_is_an_error() {
        let host = ScriptedRemote::playing(|line| {
            if line.starts_with("--no-optional-locks") {
                Said::Prints("# branch.oid abc\0# branch.head topic\0".to_owned())
            } else {
                Said::Down("host is down")
            }
        });
        let fake = fake_worktrees_at_host(&host);
        let input = GitWorkStateInput {
            project_path: fake.host_folder("repo"),
            ..Checkout::new().input()
        };
        let read = fake.worktrees.read_git_work_state(&input).await;
        assert_eq!(read.unwrap_err().to_string(), "host is down");
    }

    #[tokio::test]
    async fn the_head_of_a_fork_is_asked_for_only_by_a_whole_id() {
        let forked = Forked::new();
        for sha in ["--all", "HEAD"] {
            let detail = forked
                .read_with(|head| head.sha = Some(sha.to_owned()))
                .await;
            // So the commit counts as one nobody has.
            assert_eq!(commits(&detail).0, 1.0, "{sha}");
        }
        // A checkout with no commit yet has no work on the pull request.
        forked
            .checkout
            .git(&["checkout", "-q", "--orphan", "unborn"]);
        let unborn = forked.read_with(|_| {}).await;
        assert_eq!(commits(&unborn), (0.0, 0.0));
        assert_eq!(unborn.state.push_target.as_deref(), Some("contrib"));
    }

    #[tokio::test]
    async fn a_branch_cut_from_its_own_name_has_no_place_to_push_to() {
        let fixture = Checkout::new();
        fixture.checkout.commit_file("one");
        fixture.git(&["push", "-q", "origin", "HEAD:task-branch"]);
        let read =
            fixture.read_with(|input| input.cut_from_branch = Some(Some("task-branch".to_owned())));
        let detail = read.await;
        assert_eq!(detail.push_remote.as_deref(), Some("origin"));
        assert_eq!(detail.state.push_target, None);
    }

    /// The commit of the pull request is not missing there. Nobody knows.
    #[tokio::test]
    async fn a_computer_that_goes_away_before_the_head_is_found_is_an_error() {
        let host = ScriptedRemote::playing(|line| {
            if line.starts_with("--no-optional-locks") {
                Said::Prints("# branch.oid abc\0# branch.head topic\0".to_owned())
            } else if line.starts_with("rev-parse") {
                Said::Down("host is down")
            } else {
                Said::Prints(String::new())
            }
        });
        let fake = fake_worktrees_at_host(&host);
        let input = GitWorkStateInput {
            project_path: fake.host_folder("repo"),
            pr_head: Some(Some(GitWorkPrHead {
                sha: Some("a".repeat(40)),
                local_sha: None,
                branch: None,
                repository: None,
                maintainer_can_push: None,
            })),
            ..Checkout::new().input()
        };
        let read = fake.worktrees.read_git_work_detail(&input).await;
        assert_eq!(read.err().unwrap().to_string(), "host is down");
    }
}
