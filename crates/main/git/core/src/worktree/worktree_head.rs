//! `worktree-head.ts`: what a checkout is on, and how its commits lie to other refs.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_shared_domain::js;

use crate::error::GitError;
use crate::git::Git;
use crate::history::base_ref::{TAG_REF_PREFIX, is_option_shaped_ref};
use crate::process::git_client::{GitClient, leading_number};
use crate::process::git_command_error::is_not_a_repository_error;
use crate::process::git_read_queue::GitReadPriority;
use crate::process::push_command::is_safe_branch_name;
use crate::worktree::git_worktree_report::report;

/// `HOST_SHA_SHAPE`, and `HEX_SHA_PATTERN`, which is the same.
static SHA_SHAPE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f]{7,64}$", "i"));
static FULL_SHA_SHAPE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f]{40,64}$", "i"));
static FULL_SHA: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new("^(?:[0-9a-f]{40}|[0-9a-f]{64})$", ""));
static REF_TIP_LINE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(\S+) (refs\/\S+)$", ""));

const LOCAL_REF_PREFIX: &str = "refs/heads/";
const REMOTE_REF_PREFIX: &str = "refs/remotes/";

/// `HOST_SHA_SHAPE.test(sha)`: a commit id, whole or its first 7 digits or more.
#[must_use]
pub fn is_sha_shaped(sha: &str) -> bool {
    SHA_SHAPE.is_match(sha)
}

/// What a checkout is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreeHead {
    /// The branch. `None` on a commit without one.
    pub branch: Option<String>,
    /// The commit.
    pub sha: Option<String>,
}

/// A commit of [`CommitsSince`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSubject {
    /// Its short id.
    pub sha: String,
    /// Its first line.
    pub subject: String,
}

/// `CommitsSince`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitsSince {
    /// The short id of the newest commit.
    pub head: String,
    /// The newest ones, oldest first.
    pub commits: Vec<CommitSubject>,
    /// How many older ones are not in the list.
    pub omitted: u64,
}

/// `WorktreeWork`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeWork {
    /// The branch. `None` on a commit without one.
    pub branch: Option<String>,
    /// Commits the base has no copy of. `None` when there is no such base.
    pub commits_not_on_base: Option<u64>,
    /// Files with changes.
    pub uncommitted_files: usize,
}

/// What is nowhere else and goes with a checkout when it is removed, while its repository and the branches stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutLoss {
    Nothing,
    UncommittedFiles,
    CommitsOnNoBranch,
    /// It is no worktree of another repository. Its branches are in it, so they would go too.
    OwnRepository,
    /// Nobody knows. It never counts as nothing.
    Unreadable,
}

/// `RefsPointingAtSha`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefsPointingAtSha {
    /// Branches on a remote whose newest commit it is, without the name of the remote.
    pub remote_branches: Vec<String>,
    /// The base is there too.
    pub points_at_base_tip: bool,
}

fn branch_of(output: &str) -> Option<String> {
    Some(js::trim(output))
        .filter(|branch| !branch.is_empty() && *branch != "HEAD")
        .map(str::to_owned)
}

impl Git {
    /// `readWorktreeHead(worktreePath)`
    pub async fn read_worktree_head(&self, worktree_path: &str) -> WorktreeHead {
        self.via_git_read(
            GitReadPriority::User,
            self.read_worktree_head_unqueued(worktree_path),
        )
        .await
    }

    /// `readWorktreeHeadUnqueued(worktreePath)`
    pub async fn read_worktree_head_unqueued(&self, worktree_path: &str) -> WorktreeHead {
        self.worktree_head(worktree_path).await.unwrap_or_default()
    }

    /// `readWorktreeHeadUnqueued(worktreePath, { rethrowUnavailable: true })`: fails only when another computer
    /// cannot be reached.
    pub async fn read_worktree_head_or_unavailable(
        &self,
        worktree_path: &str,
    ) -> Result<WorktreeHead, GitError> {
        match self.worktree_head(worktree_path).await {
            Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
            head => Ok(head.unwrap_or_default()),
        }
    }

    async fn worktree_head(&self, worktree_path: &str) -> Result<WorktreeHead, GitError> {
        let client = self.git_at(worktree_path).await?;
        // The original starts git twice. The first line is the commit, the second the branch.
        let printed = client.revparse(&["HEAD", "--abbrev-ref", "HEAD"]).await?;
        let (sha, branch) = printed.split_once('\n').unwrap_or((&printed, ""));
        let sha = js::trim(sha);
        Ok(WorktreeHead {
            branch: branch_of(branch),
            sha: (!sha.is_empty()).then(|| sha.to_owned()),
        })
    }

    /// One command of a checkout when it is its turn. `None` when git refuses.
    async fn queued_raw(&self, folder: &str, args: &[&str]) -> Option<String> {
        self.via_git_read(GitReadPriority::User, async {
            let output = self.git_at(folder).await.ok()?.raw(args).await.ok()?;
            Some(js::trim(&output).to_owned())
        })
        .await
    }

    /// `resolveCommitInCheckout(worktreePath, sha)`: its whole id.
    pub async fn resolve_commit_in_checkout(
        &self,
        worktree_path: &str,
        sha: &str,
    ) -> Option<String> {
        if !is_sha_shaped(sha) {
            return None;
        }
        let commit = format!("{sha}^{{commit}}");
        let args = ["rev-parse", "--verify", "--quiet", &commit];
        self.queued_raw(worktree_path, &args)
            .await
            .filter(|full| FULL_SHA_SHAPE.is_match(full))
    }

    /// `isAncestorInCheckout(worktreePath, ancestor, descendant)`, of two whole ids.
    pub async fn is_ancestor_in_checkout(
        &self,
        worktree_path: &str,
        ancestor: &str,
        descendant: &str,
    ) -> bool {
        if ![ancestor, descendant]
            .iter()
            .all(|sha| FULL_SHA_SHAPE.is_match(sha))
        {
            return false;
        }
        self.queued_raw(worktree_path, &["merge-base", ancestor, descendant])
            .await
            .is_some_and(|base| base.to_lowercase() == ancestor.to_lowercase())
    }

    /// `readCommitsSince(worktreePath, fromSha, limit)`
    pub async fn read_commits_since(
        &self,
        worktree_path: &str,
        from_sha: &str,
        limit: u64,
    ) -> Option<CommitsSince> {
        if !is_sha_shaped(from_sha) {
            return None;
        }
        self.via_git_read(GitReadPriority::User, async {
            let client = self.git_at(worktree_path).await.ok()?;
            let range = format!("{from_sha}..HEAD");
            let head = client.revparse(&["--short", "HEAD"]).await.ok()?;
            let count = ["rev-list", "--count", "--first-parent", &range];
            let total = leading_number::<u64>(js::trim(&client.raw(&count).await.ok()?))?;
            if head.is_empty() {
                return None;
            }
            let mut commits = Vec::new();
            if total > 0 {
                let limit = format!("-n{limit}");
                let log = [
                    "log",
                    "--first-parent",
                    "--reverse",
                    &limit,
                    "--format=%h%x09%s",
                    &range,
                ];
                let output = client.raw(&log).await.ok()?;
                let lines = output
                    .split('\n')
                    .map(js::trim)
                    .filter(|line| !line.is_empty());
                commits.extend(lines.map(|line| {
                    let (sha, subject) = line.split_once('\t').unwrap_or((line, ""));
                    CommitSubject {
                        sha: sha.to_owned(),
                        subject: subject.to_owned(),
                    }
                }));
            }
            Some(CommitsSince {
                head,
                omitted: total.saturating_sub(commits.len() as u64),
                commits,
            })
        })
        .await
    }

    /// `readLocalBranchSha(repoCwd, branchName)`
    pub async fn read_local_branch_sha(&self, repo_cwd: &str, branch_name: &str) -> Option<String> {
        if !is_safe_branch_name(branch_name) {
            return None;
        }
        let reference = format!("{LOCAL_REF_PREFIX}{branch_name}");
        let args = ["rev-parse", "--verify", "--quiet", &reference];
        self.queued_raw(repo_cwd, &args)
            .await
            .filter(|sha| is_sha_shaped(sha))
    }

    /// `hasCommitsAheadOfBase(repoCwd, baseBranch, sha)`
    pub async fn has_commits_ahead_of_base(
        &self,
        repo_cwd: &str,
        base_branch: &str,
        sha: &str,
    ) -> bool {
        let range = format!("{base_branch}..{sha}");
        self.queued_raw(repo_cwd, &["rev-list", "--count", &range])
            .await
            .and_then(|count| leading_number::<u64>(&count))
            .is_some_and(|count| count > 0)
    }

    /// `isShaContainedInRef(repoCwd, ref, sha)`. `None` when git cannot tell. The original has a report here
    /// for a client that could not be made, which only a missing folder causes, and that one it skips.
    pub async fn is_sha_contained_in_ref(
        &self,
        repo_cwd: &str,
        reference: &str,
        sha: &str,
    ) -> Option<bool> {
        if reference.is_empty() || sha.is_empty() || is_option_shaped_ref(reference) {
            return None;
        }
        self.via_git_read(GitReadPriority::User, async {
            let client = self.git_at(repo_cwd).await.ok()?;
            for candidate in [format!("origin/{reference}"), reference.to_owned()] {
                let range = format!("{candidate}..{sha}");
                if let Ok(output) = client.raw(&["rev-list", "--count", &range]).await {
                    return leading_number::<u64>(js::trim(&output)).map(|ahead| ahead == 0);
                }
            }
            None
        })
        .await
    }

    /// `readWorktreeWork(worktreePath, baseBranch)`
    pub async fn read_worktree_work(
        &self,
        worktree_path: &str,
        base_branch: &str,
    ) -> Option<WorktreeWork> {
        self.via_git_read(GitReadPriority::User, async {
            let client = self.git_at(worktree_path).await.ok()?;
            let status = client.status().await.ok()?;
            let branch = client.revparse(&["--abbrev-ref", "HEAD"]).await.ok()?;
            Some(WorktreeWork {
                branch: branch_of(&branch),
                commits_not_on_base: count_commits_not_on_base(&client, base_branch).await,
                uncommitted_files: status.files.len(),
            })
        })
        .await
    }

    /// What is lost with this checkout. Ignored files do not count, as everywhere a worktree is removed.
    ///
    /// Git that was ended early reads as an empty answer here. So each answer has to hold what git always prints.
    pub async fn read_checkout_loss(&self, folder: &str) -> CheckoutLoss {
        let read = self.via_git_read(GitReadPriority::User, async {
            let client = self.git_at(folder).await.ok()?;
            let asked = ["rev-parse", "--git-dir", "--git-common-dir"];
            let folders = client.raw(&asked).await.ok()?;
            let (own, common) = js::trim(&folders).split_once('\n')?;
            // Empty only at the top of a checkout. In a folder that is none, git climbs out of it and answers for the
            // repository around it.
            let prefix = client.revparse(&["--show-prefix"]).await.ok()?;
            if !js::trim(&prefix).is_empty() {
                return None;
            }
            if js::trim(own) == js::trim(common) {
                return Some(CheckoutLoss::OwnRepository);
            }
            let asked = ["status", "--porcelain", "-b", "-u", "--null"];
            let status = client.raw(&asked).await.ok()?;
            let mut lines = status.split('\0').filter(|line| !line.is_empty());
            if !lines.next()?.starts_with("## ") {
                return None;
            }
            if lines.next().is_some() {
                return Some(CheckoutLoss::UncommittedFiles);
            }
            let elsewhere = ["--not", "--branches", "--remotes", "--tags"];
            let asked = [&["rev-list", "--count", "HEAD"][..], &elsewhere].concat();
            let commits = client.raw(&asked).await.ok()?;
            match js::trim(&commits) {
                "0" => Some(CheckoutLoss::Nothing),
                count if !count.is_empty() && count.bytes().all(|digit| digit.is_ascii_digit()) => {
                    Some(CheckoutLoss::CommitsOnNoBranch)
                }
                _ => None,
            }
        });
        read.await.unwrap_or(CheckoutLoss::Unreadable)
    }

    /// `readRefsPointingAtSha(repoCwd, sha, baseBranch)`
    pub async fn read_refs_pointing_at_sha(
        &self,
        repo_cwd: &str,
        sha: &str,
        base_branch: &str,
    ) -> RefsPointingAtSha {
        if !is_sha_shaped(sha) {
            return RefsPointingAtSha::default();
        }
        self.via_git_read(GitReadPriority::User, async {
            let error = match self.refs_pointing_at_sha(repo_cwd, sha, base_branch).await {
                Ok(refs) => return refs,
                Err(error) => error,
            };
            let is_plain_folder = is_not_a_repository_error(&error)
                && (self.remote_git_runner_for(repo_cwd).is_some()
                    || !self.is_git_repo(repo_cwd).await);
            if !matches!(error, GitError::DirectoryMissing(_)) && !is_plain_folder {
                let tags = [("stage", "refs_read")];
                report(
                    self.worktree_reporter(),
                    &error,
                    &tags,
                    ReportLevel::Warning,
                );
            }
            RefsPointingAtSha::default()
        })
        .await
    }

    async fn refs_pointing_at_sha(
        &self,
        repo_cwd: &str,
        sha: &str,
        base_branch: &str,
    ) -> Result<RefsPointingAtSha, GitError> {
        let client = self.git_at(repo_cwd).await?;
        let Some(full_sha) = resolve_full_sha(&client, sha).await? else {
            return Ok(RefsPointingAtSha::default());
        };
        let list = [
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            LOCAL_REF_PREFIX,
            REMOTE_REF_PREFIX,
        ];
        let output = client.raw(&list).await?;
        let names_the_sha =
            is_sha_shaped(base_branch) && full_sha.starts_with(&base_branch.to_lowercase());
        let mut found = RefsPointingAtSha {
            remote_branches: Vec::new(),
            points_at_base_tip: names_the_sha,
        };
        for line in output.split('\n') {
            let line = js::trim(line);
            if let Some(tip) = REF_TIP_LINE.captures(line)
                && tip.get(1).is_some_and(|sha| sha.as_str() == full_sha)
                && let Some(name) = tip.get(2)
            {
                found.add(name.as_str(), base_branch);
            }
        }
        if !found.points_at_base_tip && !base_branch.is_empty() && !found.remote_branches.is_empty()
        {
            found.points_at_base_tip = base_tag_points_at(&client, base_branch, &full_sha).await?;
        }
        Ok(found)
    }
}

impl RefsPointingAtSha {
    /// Takes in one ref that is at the commit.
    fn add(&mut self, reference: &str, base_branch: &str) {
        if let Some(branch) = reference.strip_prefix(LOCAL_REF_PREFIX) {
            self.points_at_base_tip |= branch == base_branch;
            return;
        }
        let Some(on_remote) = reference.strip_prefix(REMOTE_REF_PREFIX) else {
            return;
        };
        if on_remote == base_branch {
            self.points_at_base_tip = true;
            return;
        }
        let Some((_, name)) = on_remote.split_once('/') else {
            return;
        };
        if name == "HEAD" || name == base_branch {
            self.points_at_base_tip = true;
        } else if !name.is_empty()
            && !name.starts_with('-')
            && !self.remote_branches.iter().any(|known| known == name)
        {
            self.remote_branches.push(name.to_owned());
        }
    }
}

async fn count_commits_not_on_base(client: &GitClient, base_branch: &str) -> Option<u64> {
    if base_branch.is_empty() || base_branch.starts_with('-') {
        return None;
    }
    for candidate in [format!("origin/{base_branch}"), base_branch.to_owned()] {
        let range = format!("{candidate}...HEAD");
        let args = [
            "rev-list",
            "--count",
            "--right-only",
            "--cherry-pick",
            &range,
        ];
        if let Ok(output) = client.raw(&args).await {
            return leading_number::<u64>(js::trim(&output));
        }
    }
    None
}

async fn resolve_full_sha(client: &GitClient, sha: &str) -> Result<Option<String>, GitError> {
    let lowered = sha.to_lowercase();
    if FULL_SHA.is_match(&lowered) {
        return Ok(Some(lowered));
    }
    let commit = format!("{lowered}^{{commit}}");
    let output = client
        .raw(&["rev-parse", "--verify", "--quiet", &commit])
        .await?;
    let resolved = js::trim(&output).to_lowercase();
    Ok(FULL_SHA.is_match(&resolved).then_some(resolved))
}

/// Reads only the base's own tag, so a broken tag elsewhere does no harm.
async fn base_tag_points_at(
    client: &GitClient,
    base_branch: &str,
    full_sha: &str,
) -> Result<bool, GitError> {
    let base_tag = format!("{TAG_REF_PREFIX}{base_branch}");
    let format = "--format=%(refname)%09%(objectname)%09%(*objectname)";
    let output = client.raw(&["for-each-ref", format, &base_tag]).await?;
    Ok(output.split('\n').any(|line| {
        let mut fields = js::trim(line).split('\t');
        fields.next() == Some(base_tag.as_str()) && fields.take(2).any(|object| object == full_sha)
    }))
}

/// The cases of `tests/unit/worktree-head.test.ts`, `worktree-head-real-git.test.ts` and
/// `worktree-commits-since.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::remote_git::RemoteGitResult;
    use crate::process::remote_git::RemoteGitUnavailableError;
    use crate::test_support::{
        FakeGit, FakeRemote, Repository, fake_git, git_in, printed, real_git, real_git_with,
    };
    use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure};
    use std::fs;

    const SHA: &str = "abc1234def5678abc1234def5678abc1234def56";
    const OTHER: &str = "0123456789abcdef0123456789abcdef01234567";
    const GONE: &str = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";

    struct Checkout {
        fake: FakeGit,
        folder: tempfile::TempDir,
    }

    impl Checkout {
        /// Each answer is what git prints, or `None` for a refusal.
        fn answering(answers: &[Option<&str>]) -> Self {
            let fake = fake_git();
            for answer in answers {
                fake.answer(match answer {
                    Some(text) => printed(text),
                    None => Err(ExecError::Other("fatal: bad revision".to_owned())),
                });
            }
            Self {
                fake,
                folder: tempfile::tempdir().unwrap(),
            }
        }

        fn path(&self) -> &str {
            self.folder.path().to_str().unwrap()
        }
    }

    #[tokio::test]
    async fn reads_what_a_checkout_is_on() {
        let head = |branch: Option<&str>, sha: Option<&str>| WorktreeHead {
            branch: branch.map(str::to_owned),
            sha: sha.map(str::to_owned),
        };
        let detached = format!("{SHA}\nHEAD\n");
        for (answer, expected) in [
            (
                Some("  beef1234  \r\n  release/v2.0  \n"),
                head(Some("release/v2.0"), Some("beef1234")),
            ),
            (Some(detached.as_str()), head(None, Some(SHA))),
            (Some("   \n"), head(None, None)),
            (None, head(None, None)),
        ] {
            let checkout = Checkout::answering(&[answer]);
            let read = checkout.fake.git.read_worktree_head(checkout.path()).await;
            assert_eq!(read, expected);
            assert_eq!(
                checkout.fake.lines(),
                ["git rev-parse HEAD --abbrev-ref HEAD"]
            );
        }
    }

    /// The two questions of the original, which are the measure here.
    fn asked_one_by_one(checkout: &Repository) -> WorktreeHead {
        let ask = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            let output = git.arg("rev-parse").args(args).current_dir(checkout.path());
            let output = output.output().unwrap();
            let printed = String::from_utf8(output.stdout).unwrap();
            output.status.success().then(|| printed.trim().to_owned())
        };
        let (Some(branch), Some(sha)) = (ask(&["--abbrev-ref", "HEAD"]), ask(&["HEAD"])) else {
            return WorktreeHead::default();
        };
        WorktreeHead {
            branch: branch_of(&branch),
            sha: Some(sha),
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn one_question_says_what_two_said() {
        let (git, repository) = (real_git(), Repository::new());
        let look = async |what: &str, branch: Option<&str>| {
            let read = git.read_worktree_head(&repository.path()).await;
            assert_eq!(read, asked_one_by_one(&repository), "{what}");
            assert_eq!(read.branch.as_deref(), branch, "{what}");
        };
        look("no commit yet", None).await;
        repository.commit_file("first");
        look("a branch", Some("main")).await;
        repository.git(&["checkout", "-q", "-b", "with/slash"]);
        repository.git(&["tag", "with/slash"]);
        // Git gives a branch that shares its name with a tag as `heads/<name>`, to both.
        look("a tag of the same name", Some("heads/with/slash")).await;
        repository.git(&["checkout", "-q", "--detach"]);
        look("no branch", None).await;
    }

    #[tokio::test]
    async fn says_when_the_other_computer_is_out_of_reach() {
        let checkout = Checkout::answering(&[]);
        let remote = FakeRemote::answering_for(&checkout.fake.git, "");
        let git = &checkout.fake.git;
        remote.fail(RemoteGitUnavailableError::new("The link is down.", None).into());
        let read = git.read_worktree_head_or_unavailable(checkout.path()).await;
        assert_eq!(read.unwrap_err().to_string(), "The link is down.");
        remote.fail(RemoteGitUnavailableError::new("The link is down.", None).into());
        let read = git.read_worktree_head_unqueued(checkout.path()).await;
        assert_eq!(read, WorktreeHead::default());
        // Any other refusal is no answer.
        let read = git.read_worktree_head_or_unavailable(checkout.path()).await;
        assert_eq!(read.unwrap(), WorktreeHead::default());
    }

    #[tokio::test]
    async fn waits_for_its_turn_only_where_the_original_does() {
        let on_main = format!("{SHA}\nmain\n");
        let checkout = Checkout::answering(&[Some(&on_main)]);
        let git = checkout.fake.git.clone();
        let (hold, held) = tokio::sync::watch::channel(());
        let mut blockers = Vec::new();
        for _ in 0..2 {
            let (git, mut held) = (git.clone(), held.clone());
            blockers.push(tokio::spawn(async move {
                git.via_git_read(GitReadPriority::User, async {
                    held.changed().await.unwrap();
                })
                .await;
            }));
        }
        tokio::task::yield_now().await;
        let read = git.read_worktree_head_unqueued(checkout.path()).await;
        assert_eq!(read.branch.as_deref(), Some("main"));
        checkout.fake.answer(printed("1"));
        let path = checkout.path().to_owned();
        let queued =
            tokio::spawn(async move { git.has_commits_ahead_of_base(&path, "main", SHA).await });
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        assert_eq!(checkout.fake.lines().len(), 1);
        hold.send(()).unwrap();
        assert!(queued.await.unwrap());
        for blocker in blockers {
            blocker.await.unwrap();
        }
    }

    #[tokio::test]
    async fn counts_commits_ahead_of_a_base() {
        for (answer, ahead) in [
            (Some("  2\n"), true),
            (Some("0"), false),
            (Some("x"), false),
            (None, false),
        ] {
            let checkout = Checkout::answering(&[answer]);
            let git = &checkout.fake.git;
            assert_eq!(
                git.has_commits_ahead_of_base(checkout.path(), "develop", "abc")
                    .await,
                ahead
            );
            assert_eq!(checkout.fake.lines(), ["git rev-list --count develop..abc"]);
        }
    }

    #[tokio::test]
    async fn says_whether_a_ref_holds_a_commit() {
        for (answers, contained) in [
            (vec![Some("  0\n")], Some(true)),
            (vec![Some("1")], Some(false)),
            (vec![Some("not-a-count")], None),
            (vec![None, Some("0")], Some(true)),
            (vec![None, None], None),
        ] {
            let checkout = Checkout::answering(&answers);
            let git = &checkout.fake.git;
            let answer = git
                .is_sha_contained_in_ref(checkout.path(), "dev", "abc")
                .await;
            assert_eq!(answer, contained);
            let lines = [
                "git rev-list --count origin/dev..abc",
                "git rev-list --count dev..abc",
            ];
            assert_eq!(checkout.fake.lines(), lines[..answers.len()]);
        }
        let checkout = Checkout::answering(&[]);
        for (reference, sha) in [("", "abc"), ("main", ""), ("--output=x", "abc")] {
            let git = &checkout.fake.git;
            assert_eq!(
                git.is_sha_contained_in_ref(checkout.path(), reference, sha)
                    .await,
                None
            );
        }
        let gone = checkout
            .fake
            .git
            .is_sha_contained_in_ref("/no/such", "main", "abc");
        assert_eq!(gone.await, None);
        assert!(checkout.fake.lines().is_empty() && checkout.fake.reports.all().is_empty());
    }

    #[tokio::test]
    async fn reads_the_commit_of_a_branch_here() {
        for (answer, sha) in [
            (Some("  beef1234 \n"), Some("beef1234")),
            (Some("not-a-sha"), None),
            (None, None),
        ] {
            let checkout = Checkout::answering(&[answer]);
            let git = &checkout.fake.git;
            let read = git
                .read_local_branch_sha(checkout.path(), "feature/x")
                .await;
            assert_eq!(read.as_deref(), sha);
            assert_eq!(
                checkout.fake.lines(),
                ["git rev-parse --verify --quiet refs/heads/feature/x"]
            );
        }
        let checkout = Checkout::answering(&[]);
        for unsafe_name in ["--output=pwned", "feature/../etc", "feature; rm -rf"] {
            let git = &checkout.fake.git;
            assert_eq!(
                git.read_local_branch_sha(checkout.path(), unsafe_name)
                    .await,
                None
            );
        }
        assert!(checkout.fake.lines().is_empty());
    }

    /// The branches at `SHA`, the tags it reads, the base, and what comes out.
    type RefsCase<'a> = (&'a [&'a str], Option<&'a str>, &'a str, &'a [&'a str], bool);

    #[tokio::test]
    async fn finds_the_branches_at_a_commit() {
        let tag = |name: &str, object: &str, peeled: &str| {
            format!("refs/tags/{name}\t{object}\t{peeled}\n")
        };
        let lightweight = tag("v2", SHA, "");
        let annotated = tag("v2", OTHER, SHA);
        let elsewhere = format!("{}{}", tag("v2/rc", SHA, ""), tag("v2", OTHER, OTHER));
        let upper = SHA[..7].to_uppercase();
        let cases: &[RefsCase] = &[
            (
                &["refs/remotes/origin/maint/x", "refs/remotes/origin/y"],
                Some(""),
                "develop",
                &["maint/x", "y"],
                false,
            ),
            (
                &["refs/remotes/origin/r"],
                Some(&lightweight),
                "v2",
                &["r"],
                true,
            ),
            (
                &["refs/remotes/origin/r"],
                Some(&annotated),
                "v2",
                &["r"],
                true,
            ),
            (
                &["refs/remotes/origin/r"],
                Some(&elsewhere),
                "v2",
                &["r"],
                false,
            ),
            (&["refs/remotes/origin/r"], None, "", &["r"], false),
            (&["refs/remotes/origin/r"], None, SHA, &["r"], true),
            (&["refs/remotes/origin/r"], None, &upper, &["r"], true),
            (
                &["refs/remotes/origin/r"],
                Some(""),
                "abc9999",
                &["r"],
                false,
            ),
            (
                &[
                    "refs/heads/develop",
                    "refs/heads/mine",
                    "refs/remotes/origin/s",
                ],
                None,
                "develop",
                &["s"],
                true,
            ),
            (&["refs/remotes/origin/develop"], None, "develop", &[], true),
            (
                &["refs/remotes/origin/develop"],
                None,
                "origin/develop",
                &[],
                true,
            ),
            (
                &["refs/remotes/origin/HEAD", "refs/remotes/origin/s"],
                None,
                "develop",
                &["s"],
                true,
            ),
            (
                &["refs/remotes/origin/x", "refs/remotes/upstream/x"],
                Some(""),
                "develop",
                &["x"],
                false,
            ),
            (
                &["refs/remotes/origin/--output=x", "refs/remotes/origin/ok"],
                Some(""),
                "develop",
                &["ok"],
                false,
            ),
            (
                &["refs/tags/v1", "refs/remotes/origin", "nonsense"],
                None,
                "develop",
                &[],
                false,
            ),
        ];
        for (refs, tags, base, branches, at_base) in cases {
            let mut output =
                format!("0\n{SHA}\n{OTHER} refs/remotes/origin/else\n{OTHER} refs/heads/develop\n");
            for reference in *refs {
                output.push_str(&format!("{SHA} {reference}\n"));
            }
            let answers: Vec<Option<&str>> = [Some(output.as_str()), *tags]
                .into_iter()
                .filter(Option::is_some)
                .collect();
            let checkout = Checkout::answering(&answers);
            let git = &checkout.fake.git;
            let found = git
                .read_refs_pointing_at_sha(checkout.path(), &SHA.to_uppercase(), base)
                .await;
            assert_eq!(found.remote_branches, *branches, "{refs:?} {base}");
            assert_eq!(found.points_at_base_tip, *at_base, "{refs:?} {base}");
            let list =
                "git for-each-ref --format=%(objectname) %(refname) refs/heads/ refs/remotes/";
            let mut lines = vec![list.to_owned()];
            if tags.is_some() {
                let format = "--format=%(refname)%09%(objectname)%09%(*objectname)";
                lines.push(format!("git for-each-ref {format} refs/tags/{base}"));
            }
            assert_eq!(checkout.fake.lines(), lines);
        }
    }

    #[tokio::test]
    async fn finds_no_branches_without_a_commit() {
        let checkout = Checkout::answering(&[Some("")]);
        let git = &checkout.fake.git;
        for sha in ["--output=pwned", "", &SHA[..7]] {
            let found = git
                .read_refs_pointing_at_sha(checkout.path(), sha, "develop")
                .await;
            assert_eq!(found, RefsPointingAtSha::default());
        }
        let resolve = format!("git rev-parse --verify --quiet {}^{{commit}}", &SHA[..7]);
        assert_eq!(checkout.fake.lines(), [resolve]);
        let gone = git
            .read_refs_pointing_at_sha("/no/such/folder", SHA, "develop")
            .await;
        assert_eq!(gone, RefsPointingAtSha::default());
        assert!(checkout.fake.reports.all().is_empty());

        // The branches are read, and the tag is not: nothing of it counts.
        let branches = format!("{SHA} refs/remotes/origin/r\n");
        let checkout = Checkout::answering(&[Some(&branches), None]);
        let git = &checkout.fake.git;
        let found = git
            .read_refs_pointing_at_sha(checkout.path(), SHA, "v2")
            .await;
        assert_eq!(found, RefsPointingAtSha::default());
        assert_eq!(
            checkout.fake.reports.all(),
            ["stage=refs_read source=git_worktree error_name=Error warning"]
        );
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn reads_refs_beside_broken_ones() {
        let repository = Repository::new();
        let head = repository.commit_file("initial");
        repository.git(&["update-ref", "refs/remotes/origin/team-branch", "HEAD"]);
        repository.git(&["tag", "-a", "-m", "release", "v1"]);
        for broken in ["refs/remotes/origin/ghost", "refs/tags/broken"] {
            repository.write(&format!(".git/{broken}"), format!("{GONE}\n").as_bytes());
        }
        let (git, reports) = real_git_with();
        let folder = repository.path();
        let found = |points_at_base_tip| RefsPointingAtSha {
            remote_branches: vec!["team-branch".to_owned()],
            points_at_base_tip,
        };
        let read =
            async |sha: &str, base: &str| git.read_refs_pointing_at_sha(&folder, sha, base).await;
        assert_eq!(read(&head, "develop").await, found(false));
        assert_eq!(read(&head[..7], "v1").await, found(true));
        assert_eq!(
            read("deadbee", "develop").await,
            RefsPointingAtSha::default()
        );
        assert!(reports.all().is_empty());

        assert_eq!(read(&head, "broken").await, RefsPointingAtSha::default());
        let report = reports.all().remove(0);
        assert!(
            report.contains(" stage=refs_read ") && report.ends_with(" warning"),
            "{report}"
        );

        // A folder with no repository is nothing to report.
        let plain = tempfile::tempdir().unwrap();
        let plain = plain.path().to_str().unwrap();
        let none = git.read_refs_pointing_at_sha(plain, &head, "main").await;
        assert_eq!(none, RefsPointingAtSha::default());
        assert_eq!(reports.all().len(), 1);
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn knows_an_ancestor_and_a_whole_id() {
        let repository = Repository::new();
        let base = repository.commit_file("base");
        let tip = repository.commit_file("tip");
        repository.git(&["checkout", "-q", "-b", "side", &base]);
        let side = repository.commit_file("side");
        let (git, folder) = (real_git(), repository.path());
        for (ancestor, descendant, expected) in [
            (base.as_str(), tip.as_str(), true),
            (&tip, &base, false),
            (&base.to_uppercase(), &base, true),
            (&side, &tip, false),
            (&base[..7], &tip, false),
            (GONE, &tip, false),
        ] {
            let answer = git
                .is_ancestor_in_checkout(&folder, ancestor, descendant)
                .await;
            assert_eq!(answer, expected, "{ancestor} {descendant}");
        }
        let resolve = async |sha: &str| git.resolve_commit_in_checkout(&folder, sha).await;
        assert_eq!(resolve(&base[..7]).await, Some(base.clone()));
        for no_commit in ["deadbee", "main", &base[..6]] {
            assert_eq!(resolve(no_commit).await, None);
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn compares_a_real_branch_with_others() {
        const BRANCH: &str = "größe/日本";
        let repository = Repository::new();
        repository.commit_file("base");
        repository.git(&["checkout", "-q", "-b", BRANCH]);
        let own = repository.commit_file("own");
        let (git, folder) = (real_git(), repository.path());
        for (branch, tip, is_ahead, holds_it) in [
            ("main", false, true, Some(false)),
            (BRANCH, true, false, Some(true)),
            ("nowhere", false, false, None),
        ] {
            let ahead = git.has_commits_ahead_of_base(&folder, branch, &own).await;
            let held = git.is_sha_contained_in_ref(&folder, branch, &own).await;
            assert_eq!((ahead, held), (is_ahead, holds_it), "{branch}");
            let found = git.read_local_branch_sha(&folder, branch).await;
            assert_eq!(found.as_ref() == Some(&own), tip, "{branch}");
            assert_eq!(found.is_none(), branch == "nowhere");
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn lists_the_commits_since_one() {
        let repository = Repository::new();
        repository.commit_file("first");
        repository.git(&["checkout", "-q", "-b", "task"]);
        let start = repository.commit_file("task work");
        let (git, folder) = (real_git(), repository.path());
        let since = async |limit| {
            git.read_commits_since(&folder, &start, limit)
                .await
                .unwrap()
        };
        let none = since(20).await;
        assert!(none.commits.is_empty() && none.omitted == 0 && start.starts_with(&none.head));
        for subject in ["one", "two"] {
            repository.commit_file(subject);
        }
        repository.git(&["checkout", "-q", "main"]);
        repository.commit_file("main one");
        repository.git(&["checkout", "-q", "task"]);
        repository.git(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge main into task",
            "main",
        ]);
        let subjects = |found: &CommitsSince| -> Vec<String> {
            found
                .commits
                .iter()
                .map(|commit| commit.subject.clone())
                .collect()
        };
        let all = since(20).await;
        assert_eq!(subjects(&all), ["one", "two", "Merge main into task"]);
        assert_eq!(all.commits[2].sha, all.head);
        let newest = since(2).await;
        assert_eq!(subjects(&newest), ["two", "Merge main into task"]);
        assert_eq!(newest.omitted, 1);
        for no_start in ["--output=x", "abcdef1234567"] {
            assert_eq!(git.read_commits_since(&folder, no_start, 20).await, None);
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn sums_up_the_work_in_a_checkout() {
        let repository = Repository::new();
        repository.commit_file("base");
        repository.git(&["checkout", "-q", "-b", "task"]);
        let picked = repository.commit_file("picked");
        repository.commit_file("own");
        repository.git(&["checkout", "-q", "main"]);
        repository.commit_file("other work");
        repository.git(&["cherry-pick", &picked]);
        repository.git(&["checkout", "-q", "task"]);
        fs::write(repository.at("new.txt"), "x").unwrap();
        let (git, folder) = (real_git(), repository.path());
        for (base, commits_not_on_base) in [
            ("main", Some(1)),
            ("nowhere", None),
            ("-x", None),
            ("", None),
        ] {
            assert_eq!(
                git.read_worktree_work(&folder, base).await,
                Some(WorktreeWork {
                    branch: Some("task".to_owned()),
                    commits_not_on_base,
                    uncommitted_files: 1,
                })
            );
        }
        repository.git(&["checkout", "-q", "--detach"]);
        assert_eq!(
            git.read_worktree_work(&folder, "main")
                .await
                .unwrap()
                .branch,
            None
        );
        let missing = repository.at("missing");
        assert_eq!(git.read_worktree_work(&missing, "main").await, None);
        // The branch on origin comes first, when there is one.
        repository.git(&["update-ref", "refs/remotes/origin/main", "task"]);
        let work = git.read_worktree_work(&folder, "main").await.unwrap();
        assert_eq!(work.commits_not_on_base, Some(0));
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn says_what_goes_with_a_checkout() {
        let repository = Repository::new();
        repository.write(".gitignore", b"*.log\n");
        repository.commit_file("base");
        let git = real_git();
        let look = async |folder: &str| git.read_checkout_loss(&repository.at(folder)).await;
        let worktree = |name: &str| {
            let folder = format!(".kangentic/worktrees/{name}");
            repository.git(&["worktree", "add", "-q", "-b", name, &folder]);
            folder
        };

        let clean = worktree("clean");
        repository.write(&format!("{clean}/server.log"), b"ignored");
        assert_eq!(look(&clean).await, CheckoutLoss::Nothing);

        for (name, file) in [("new", "größe 1.txt"), ("changed", "base.txt")] {
            let folder = worktree(name);
            repository.write(&format!("{folder}/{file}"), b"only here");
            assert_eq!(
                look(&folder).await,
                CheckoutLoss::UncommittedFiles,
                "{name}"
            );
        }

        // A commit that another branch, a tag or a remote has stays. The checkout itself is on none of them.
        let detached = worktree("detached");
        let at = repository.at(&detached);
        let here = |args: &[&str]| git_in(std::path::Path::new(&at), args);
        here(&["checkout", "-q", "--detach"]);
        assert_eq!(look(&detached).await, CheckoutLoss::Nothing);
        here(&["commit", "-q", "--allow-empty", "-m", "only here"]);
        assert_eq!(look(&detached).await, CheckoutLoss::CommitsOnNoBranch);
        here(&["tag", "kept"]);
        assert_eq!(look(&detached).await, CheckoutLoss::Nothing);

        // No checkout, though the repository around it is clean.
        repository.write(".kangentic/worktrees/notes/plan.txt", b"only here");
        let notes = look(".kangentic/worktrees/notes").await;
        assert_eq!(notes, CheckoutLoss::Unreadable);
        assert_eq!(look("nowhere").await, CheckoutLoss::Unreadable);

        // Its branches are in it alone.
        let clone = repository.at(".kangentic/worktrees/clone");
        repository.git(&["clone", "-q", &repository.path(), &clone]);
        let own = look(".kangentic/worktrees/clone").await;
        assert_eq!(own, CheckoutLoss::OwnRepository);

        // Its repository is gone.
        std::fs::write(repository.at(&format!("{clean}/.git")), "gitdir: /gone\n").unwrap();
        assert_eq!(look(&clean).await, CheckoutLoss::Unreadable);
    }

    /// Git that was ended prints nothing, or half of it. Taken for a clean checkout, it costs the files in it.
    #[tokio::test]
    async fn an_answer_that_git_never_gives_is_no_clean_checkout() {
        const FOLDERS: &str = "/repo/.git/worktrees/1\n/repo/.git\n";
        const CLEAN: &str = "## task-1\0";
        for (answers, expected) in [
            (
                [Some(FOLDERS), Some(""), Some(CLEAN), Some("0\n")],
                CheckoutLoss::Nothing,
            ),
            (
                [Some(FOLDERS), Some(""), Some(CLEAN), Some("12\n")],
                CheckoutLoss::CommitsOnNoBranch,
            ),
            (
                [Some(FOLDERS), Some(""), Some(""), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), Some(""), Some("?? file\0"), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), Some(""), Some(CLEAN), Some("")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), Some(""), Some(CLEAN), Some("x1")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(""), Some(""), Some(CLEAN), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some("/repo/.git\n"), Some(""), Some(CLEAN), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), Some("src/\n"), Some(CLEAN), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [None, Some(""), Some(CLEAN), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), None, Some(CLEAN), Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), Some(""), None, Some("0\n")],
                CheckoutLoss::Unreadable,
            ),
            (
                [Some(FOLDERS), Some(""), Some(CLEAN), None],
                CheckoutLoss::Unreadable,
            ),
        ] {
            let checkout = Checkout::answering(&answers);
            let git = &checkout.fake.git;
            let loss = git.read_checkout_loss(checkout.path()).await;
            assert_eq!(loss, expected, "{answers:?}");
        }
    }

    /// An answer that is no number is an answer, so the branch here is not asked about.
    #[tokio::test]
    async fn asks_no_second_branch_after_an_answer() {
        let checkout = Checkout::answering(&[Some(""), Some("task"), Some("x"), Some("3")]);
        let git = &checkout.fake.git;
        let work = git
            .read_worktree_work(checkout.path(), "main")
            .await
            .unwrap();
        assert_eq!(work.commits_not_on_base, None);
        assert_eq!(checkout.fake.lines().len(), 3);
    }

    #[tokio::test]
    async fn keeps_a_commit_without_a_subject() {
        let checkout = Checkout::answering(&[
            Some("abc1235"),
            Some("2"),
            Some("abc1234\t\nabc1235\tone\n"),
        ]);
        let git = &checkout.fake.git;
        let since = git
            .read_commits_since(checkout.path(), SHA, 20)
            .await
            .unwrap();
        let commits: Vec<(&str, &str)> = since
            .commits
            .iter()
            .map(|commit| (commit.sha.as_str(), commit.subject.as_str()))
            .collect();
        assert_eq!(commits, [("abc1234", ""), ("abc1235", "one")]);
    }

    /// Git says the same of a plain folder and of a worktree whose repository is lost. Only the second is told
    /// of, and nobody can tell them apart on another computer.
    #[tokio::test]
    async fn reports_a_lost_repository_and_not_a_plain_folder() {
        const SAID: &str = "fatal: not a git repository (or any of the parent directories): .git\n";
        for (has_git, is_remote, reported) in [(false, false, 0), (true, false, 1), (true, true, 0)]
        {
            let checkout = Checkout::answering(&[]);
            let git = &checkout.fake.git;
            if has_git {
                fs::write(checkout.folder.path().join(".git"), "gitdir: /gone\n").unwrap();
            }
            if is_remote {
                FakeRemote::answering_for(git, "").answer(RemoteGitResult {
                    code: 128,
                    stdout: Vec::new(),
                    stderr: SAID.to_owned(),
                });
            }
            checkout
                .fake
                .answer(Err(ExecError::Failed(Box::new(ExecFailure {
                    message: "Command failed: git".to_owned(),
                    code: None,
                    exit_code: Some(128),
                    killed: false,
                    signal: None,
                    stdout: String::new(),
                    stderr: SAID.to_owned(),
                    cmd: None,
                }))));
            let found = git
                .read_refs_pointing_at_sha(checkout.path(), SHA, "main")
                .await;
            assert_eq!(found, RefsPointingAtSha::default());
            let reports = checkout.fake.reports.all();
            assert_eq!(reports.len(), reported, "{has_git} {is_remote} {reports:?}");
        }
    }

    #[tokio::test]
    async fn lists_no_commits_for_a_head_without_a_name() {
        let checkout = Checkout::answering(&[Some("\n"), Some("3\n")]);
        let git = &checkout.fake.git;
        let read = git.read_commits_since(checkout.path(), SHA, 5).await;
        assert!(read.is_none());
        assert_eq!(checkout.fake.lines().len(), 2);
    }
}
