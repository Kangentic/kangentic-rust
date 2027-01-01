//! `worktree-add.ts`: `git worktree add`, `git switch` and `git checkout`, which run the repository's
//! `post-checkout` hook last and fail when it does.
//!
//! By then the checkout is whole, so such a hook would fail every start in the project. Git's exit code does not
//! tell that from a checkout that stopped halfway, so what is on the disk decides, and a doubt leaves it failed.
//!
//! The hook's output goes to this app's own log. It is the project's text, so no report has it.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_git_core::GitError;
use kangentic_git_core::process::git_client::GitClient;
use kangentic_git_core::process::git_command_error::{GitCommandError, WorktreeLeft};
use kangentic_shared_domain::js;
use tokio_util::sync::CancellationToken;

use crate::error::WorktreeError;
use crate::state::worktree_porcelain::{PorcelainWorktree, parse_worktree_porcelain};
use crate::worktrees::Worktrees;

/// `HOOK_OUTPUT_LOG_CHARS`: how much of the end of a hook's output the log keeps.
pub const HOOK_OUTPUT_LOG_CHARS: usize = 2_000;

/// `longPathsCommandConfig()`: Windows refuses long file names without it.
#[must_use]
pub fn long_paths_command_config(platform: Platform) -> Vec<String> {
    if platform.is_windows() {
        vec!["-c".to_owned(), "core.longpaths=true".to_owned()]
    } else {
        Vec::new()
    }
}

/// `ExpectedHead`: where HEAD of the new worktree has to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExpectedHead {
    Branch(String),
    /// The commit [`start_commit_of`] read before. Without one, a failed add stays failed.
    DetachedAt(Option<String>),
}

/// `WorktreeAdd`
pub(crate) struct WorktreeAdd<'a> {
    pub worktree_path: &'a str,
    /// The whole command, with its `-c` options.
    pub args: &'a [String],
    pub expected: ExpectedHead,
    /// The folder is there and empty, because it could not be removed.
    pub reuses_empty_folder: bool,
    pub signal: Option<&'a CancellationToken>,
}

/// `AfterFailedAdd`
enum AfterFailedAdd {
    /// Only the exit code was bad.
    Finished,
    Left(WorktreeLeft),
}

/// `startCommitOf(git, startPoint)`: the commit it names now. A fetch during the checkout may move it, so it is
/// read before.
pub(crate) async fn start_commit_of(git: &GitClient, start_point: &str) -> Option<String> {
    let commit = commit_of(git, start_point).await.ok()?;
    (!commit.is_empty()).then_some(commit)
}

/// `commitOf(git, revision)`
async fn commit_of(git: &GitClient, revision: &str) -> Result<String, GitError> {
    let revision = format!("{revision}^{{commit}}");
    let commit = git.raw(&["rev-parse", "--verify", &revision]).await?;
    Ok(js::trim(&commit).to_owned())
}

fn log_finished_anyway(command: &str, folder: &str, error: &GitCommandError) {
    let output = js::trim(&error.stderr);
    let output = js::last_units(output, HOOK_OUTPUT_LOG_CHARS);
    tracing::warn!(
        "[WORKTREE] git {command} exited {} after it finished {folder}, as a failing post-checkout hook makes \
         it do. The checkout is used as it is. Git wrote:\n{output}",
        error.exit_code
    );
}

/// Whether `git status --porcelain --branch` names no change. `None` when it did not even name the branch, as
/// one that was cut short.
fn is_clean(status: &str) -> Option<bool> {
    let mut lines = status.trim_end_matches(js::is_space).split('\n');
    let is_answer = lines.next().is_some_and(|line| line.starts_with("## "));
    is_answer.then(|| lines.next().is_none())
}

/// `isLocalBranch(git, name)`
async fn is_local_branch(git: &GitClient, name: &str) -> Result<bool, GitError> {
    let reference = format!("refs/heads/{name}");
    let listed = git
        .raw(&["for-each-ref", "--format=%(refname)", &reference])
        .await?;
    Ok(listed.split('\n').any(|line| line == reference))
}

/// `isCheckedOut(git, ref, mustBeClean)`
async fn is_checked_out(
    git: &GitClient,
    reference: &str,
    must_be_clean: bool,
) -> Result<bool, GitError> {
    let head = git.raw(&["symbolic-ref", "-q", "HEAD"]).await?;
    let head = js::trim(&head);
    if head != format!("refs/heads/{reference}") {
        // A tag or a commit leaves HEAD at its commit. A branch here never does.
        if !head.is_empty() || is_local_branch(git, reference).await? {
            return Ok(false);
        }
        if commit_of(git, "HEAD").await? != commit_of(git, reference).await? {
            return Ok(false);
        }
    }
    if !must_be_clean {
        return Ok(true);
    }
    let status = git
        .raw(&["status", "--porcelain", "--branch", "--untracked-files=no"])
        .await?;
    Ok(is_clean(&status) == Some(true))
}

/// `isOnNewBranch(worktreeGit, branchName, startCommit)`
async fn is_on_new_branch(
    git: &GitClient,
    branch_name: &str,
    start_commit: Option<&str>,
) -> Result<bool, GitError> {
    let Some(start_commit) = start_commit else {
        return Ok(false);
    };
    let head = git.raw(&["symbolic-ref", "-q", "HEAD"]).await?;
    Ok(js::trim(&head) == format!("refs/heads/{branch_name}")
        && commit_of(git, "HEAD").await? == start_commit)
}

/// `switchToNewBranch(worktreeGit, claim)`: `git switch` to a task's new branch, by which a task takes a spare
/// worktree. Only HEAD is looked at after a failure, because the spare's script may have changed files long before.
pub(crate) async fn switch_to_new_branch(
    git: &GitClient,
    worktree_path: &str,
    args: &[String],
    branch_name: &str,
    start_commit: Option<&str>,
) -> Result<(), GitError> {
    let Err(error) = git.raw(args).await else {
        return Ok(());
    };
    match &error {
        // A look that fails leaves the switch failed.
        GitError::Command(refusal)
            if is_on_new_branch(git, branch_name, start_commit)
                .await
                .unwrap_or(false) =>
        {
            log_finished_anyway("switch", worktree_path, refusal);
            Ok(())
        }
        _ => Err(error),
    }
}

/// `checkOutRef(git, { directory, ref, mustBeClean })`: `git checkout` in a folder that is checked out already.
///
/// # Errors
/// With git's own, unless HEAD is where it was asked to be.
pub async fn check_out_ref(
    git: &GitClient,
    directory: &str,
    reference: &str,
    must_be_clean: bool,
) -> Result<(), GitError> {
    let Err(error) = git.checkout(reference).await else {
        return Ok(());
    };
    match &error {
        // A look that fails leaves the checkout failed.
        GitError::Command(refusal)
            if is_checked_out(git, reference, must_be_clean)
                .await
                .unwrap_or(false) =>
        {
            log_finished_anyway("checkout", directory, refusal);
            Ok(())
        }
        _ => Err(error),
    }
}

impl Worktrees {
    /// `addWorktree(git, add)`. An error says what is left in the folder.
    pub(crate) async fn add_worktree(
        &self,
        git: &GitClient,
        add: WorktreeAdd<'_>,
    ) -> Result<(), GitError> {
        let was_free = self
            .is_folder_free(add.worktree_path, add.reuses_empty_folder)
            .await;
        let error = match git.raw(add.args).await {
            Ok(_) => return Ok(()),
            Err(error) => error,
        };
        let GitError::Command(mut refusal) = error else {
            return Err(error);
        };
        if add.signal.is_some_and(CancellationToken::is_cancelled) {
            return Err(refusal.into());
        }
        // One that was there before is not this add's, however whole it looks.
        let after = if was_free {
            let state = self.state_after_failed_add(git, &add).await;
            state.unwrap_or(AfterFailedAdd::Left(WorktreeLeft::Unknown))
        } else {
            AfterFailedAdd::Left(WorktreeLeft::Unknown)
        };
        match after {
            AfterFailedAdd::Finished => {
                log_finished_anyway("worktree add", add.worktree_path, &refusal);
                Ok(())
            }
            AfterFailedAdd::Left(left) => {
                refusal.worktree_left = Some(left);
                Err(refusal.into())
            }
        }
    }

    /// `stateAfterFailedAdd(git, add)`
    async fn state_after_failed_add(
        &self,
        git: &GitClient,
        add: &WorktreeAdd<'_>,
    ) -> Result<AfterFailedAdd, WorktreeError> {
        let left = |left| Ok(AfterFailedAdd::Left(left));
        if self.is_folder_free(add.worktree_path, true).await {
            return left(WorktreeLeft::None);
        }
        let Some(listed) = self.listed_worktree(git, add.worktree_path).await? else {
            return left(WorktreeLeft::Partial);
        };
        if listed.locked {
            return left(WorktreeLeft::Partial);
        }
        let is_on_expected_head = match &add.expected {
            ExpectedHead::Branch(branch) => listed.branch.as_ref() == Some(branch),
            ExpectedHead::DetachedAt(commit) => {
                listed.branch.is_none() && listed.head.is_some() && listed.head == *commit
            }
        };
        if !is_on_expected_head {
            return left(WorktreeLeft::Modified);
        }
        // Without the option for long paths, git takes every file with one for deleted. The worktree's own
        // settings get it only later.
        let mut args = long_paths_command_config(self.platform());
        args.extend(
            ["status", "--porcelain", "--branch", "--untracked-files=all"].map(str::to_owned),
        );
        let status = self.raw(add.worktree_path, &args).await?;
        match is_clean(&status) {
            Some(true) => Ok(AfterFailedAdd::Finished),
            Some(false) => left(WorktreeLeft::Modified),
            None => left(WorktreeLeft::Unknown),
        }
    }

    /// `listedWorktree(git, worktreePath)`
    async fn listed_worktree(
        &self,
        git: &GitClient,
        worktree_path: &str,
    ) -> Result<Option<PorcelainWorktree>, WorktreeError> {
        let platform = self.platform();
        let path = worktree_path.to_owned();
        let real_path = self.on_disk(move |disk| disk.realpath(&path)).await?;
        let output = git.raw(&["worktree", "list", "--porcelain"]).await?;
        let is_it = |entry: &PorcelainWorktree| {
            is_same_path(&entry.path, &real_path, platform)
                || is_same_path(&entry.path, worktree_path, platform)
        };
        Ok(parse_worktree_porcelain(&output).into_iter().find(is_it))
    }

    /// `folderIsFree(folder, emptyCounts)`: nothing is there, or an empty folder when that counts. One that
    /// cannot be read is not free.
    async fn is_folder_free(&self, folder: &str, empty_counts: bool) -> bool {
        let platform = self.platform();
        let path = folder.to_owned();
        match self
            .on_disk(move |disk| disk.readdir(&path, platform))
            .await
        {
            Ok(names) => empty_counts && names.is_empty(),
            Err(error) => error.is("ENOENT"),
        }
    }
}

/// The cases of `tests/unit/worktree-post-checkout-hook.test.ts`. The hooks are real, and run by git.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FaultyDisk, Played, Programs, Repository, fake_worktrees_starting, git_in, real_worktrees,
    };

    struct Fixture {
        repository: Repository,
        worktrees: Worktrees,
    }

    impl Fixture {
        /// A repository with a commit, and a hook when it says something.
        fn new(hook: &str) -> Self {
            let repository = Repository::new();
            repository.commit_file("first");
            let fixture = Self {
                repository,
                worktrees: real_worktrees(),
            };
            fixture.hook(hook);
            fixture
        }

        fn hook(&self, script: &str) {
            let path = self.repository.at(".git/hooks/post-checkout");
            if script.is_empty() {
                return;
            }
            self.repository.write(
                ".git/hooks/post-checkout",
                &format!("#!/bin/sh\n{script}\n"),
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let _ = path;
        }

        async fn git(&self) -> GitClient {
            self.worktrees
                .git()
                .git_at(&self.repository.path())
                .await
                .unwrap()
        }

        /// Adds a worktree on the new branch `task`, or detached, and gives what a failure left.
        async fn add(
            &self,
            expected: ExpectedHead,
            reuses: bool,
        ) -> Result<(), Option<WorktreeLeft>> {
            let path = self.repository.at("tree");
            let mut args = long_paths_command_config(self.worktrees.platform());
            args.extend(["worktree", "add"].map(str::to_owned));
            match &expected {
                ExpectedHead::Branch(_) => {
                    args.extend(["-b".into(), "task".into(), path.clone(), "main".into()])
                }
                ExpectedHead::DetachedAt(_) => {
                    args.extend(["--detach".into(), path.clone(), "main".into()])
                }
            }
            let add = WorktreeAdd {
                worktree_path: &path,
                args: &args,
                expected,
                reuses_empty_folder: reuses,
                signal: None,
            };
            let added = self.worktrees.add_worktree(&self.git().await, add).await;
            added.map_err(|error| match error {
                GitError::Command(error) => error.worktree_left,
                error => panic!("{error}"),
            })
        }
    }

    fn branch(name: &str) -> ExpectedHead {
        ExpectedHead::Branch(name.to_owned())
    }

    #[tokio::test]
    async fn a_hook_that_fails_leaves_the_worktree_as_made() {
        let fixture = Fixture::new("echo no such tool >&2\nexit 3");
        assert_eq!(fixture.add(branch("task"), false).await, Ok(()));
        let tree = fixture.repository.at("tree");
        assert_eq!(git_in(&tree, &["branch", "--show-current"]).trim(), "task");

        let fixture = Fixture::new("exit 1");
        let commit = start_commit_of(&fixture.git().await, "main").await;
        assert_eq!(
            fixture.add(ExpectedHead::DetachedAt(commit), false).await,
            Ok(())
        );

        let fixture = Fixture::new("exit 1");
        fixture.repository.make_folder("tree");
        assert_eq!(fixture.add(branch("task"), true).await, Ok(()));
    }

    #[tokio::test]
    async fn a_doubt_leaves_the_add_failed_and_says_what_is_there() {
        let modified = Err(Some(WorktreeLeft::Modified));
        for hook in [
            "echo changed > first.txt; exit 1",
            "echo new > new.txt; exit 1",
            "git symbolic-ref HEAD refs/heads/other; exit 1",
        ] {
            assert_eq!(
                Fixture::new(hook).add(branch("task"), false).await,
                modified,
                "{hook}"
            );
        }
        let unknown = Err(Some(WorktreeLeft::Unknown));
        assert_eq!(
            Fixture::new("echo broken > .git; exit 1")
                .add(branch("task"), false)
                .await,
            unknown
        );

        let fixture = Fixture::new("exit 1");
        assert_eq!(
            fixture.add(ExpectedHead::DetachedAt(None), false).await,
            modified
        );
        let other = "a".repeat(40);
        let fixture = Fixture::new("exit 1");
        assert_eq!(
            fixture
                .add(ExpectedHead::DetachedAt(Some(other)), false)
                .await,
            modified
        );
    }

    #[tokio::test]
    async fn a_refused_add_left_nothing_and_one_beside_another_worktree_is_not_known() {
        let fixture = Fixture::new("");
        fixture.repository.git(&["branch", "task"]);
        assert_eq!(
            fixture.add(branch("task"), false).await,
            Err(Some(WorktreeLeft::None))
        );

        // It is whole and on the branch, but this add did not make it.
        let fixture = Fixture::new("");
        fixture
            .repository
            .git(&["worktree", "add", "-q", "tree", "-b", "task"]);
        assert_eq!(
            fixture.add(branch("task"), false).await,
            Err(Some(WorktreeLeft::Unknown))
        );
    }

    #[tokio::test]
    async fn an_add_that_was_called_off_stays_failed() {
        let fixture = Fixture::new("exit 1");
        let path = fixture.repository.at("tree");
        let signal = CancellationToken::new();
        signal.cancel();
        let args = ["worktree", "add", "-b", "task", &path, "main"].map(str::to_owned);
        let add = WorktreeAdd {
            worktree_path: &path,
            args: &args,
            expected: branch("task"),
            reuses_empty_folder: false,
            signal: Some(&signal),
        };
        let added = fixture
            .worktrees
            .add_worktree(&fixture.git().await, add)
            .await;
        assert!(matches!(added, Err(GitError::Command(error)) if error.worktree_left.is_none()));
    }

    #[tokio::test]
    async fn a_checkout_counts_when_head_is_where_it_was_asked_to_be() {
        let fixture = Fixture::new("exit 1");
        let repository = &fixture.repository;
        repository.git(&["branch", "work"]);
        repository.git(&["tag", "v1"]);
        let last = repository.commit_file("second");
        let git = fixture.git().await;
        let folder = repository.path();
        let head = || {
            repository
                .git(&["rev-parse", "--abbrev-ref", "HEAD"])
                .trim()
                .to_owned()
        };

        check_out_ref(&git, &folder, "work", true).await.unwrap();
        assert_eq!(head(), "work");
        check_out_ref(&git, &folder, "v1", true).await.unwrap();
        assert_eq!(head(), "HEAD");
        check_out_ref(&git, &folder, &last, true).await.unwrap();

        assert!(
            check_out_ref(&git, &folder, "nowhere", false)
                .await
                .is_err()
        );
        // HEAD is at the branch's commit, and not on the branch.
        let is_on = is_checked_out(&git, "main", false).await;
        assert!(!is_on.unwrap());
    }

    #[tokio::test]
    async fn a_checkout_that_has_to_be_clean_fails_when_the_hook_changed_a_file() {
        let fixture = Fixture::new("echo changed > first.txt; exit 1");
        fixture.repository.git(&["branch", "work"]);
        let git = fixture.git().await;
        let folder = fixture.repository.path();
        assert!(check_out_ref(&git, &folder, "work", true).await.is_err());
        check_out_ref(&git, &folder, "work", false).await.unwrap();
    }

    #[tokio::test]
    async fn a_switch_counts_when_the_spare_is_on_the_new_branch_at_its_start() {
        let fixture = Fixture::new("exit 1");
        let repository = &fixture.repository;
        let git = fixture.git().await;
        let start = start_commit_of(&git, "main").await;
        let folder = repository.path();
        for name in ["one", "two", "three"] {
            repository.git(&["branch", name, "main"]);
        }
        let switch = async |name: &str, start: Option<&str>| {
            let args = ["switch", name].map(str::to_owned);
            switch_to_new_branch(&git, &folder, &args, name, start).await
        };
        switch("one", start.as_deref()).await.unwrap();
        switch("two", None).await.unwrap_err();
        switch("three", Some("another commit")).await.unwrap_err();
        // Git refuses a branch that is not there, and HEAD stays on another one.
        switch("nowhere", start.as_deref()).await.unwrap_err();
    }

    #[test]
    fn a_status_that_was_cut_short_proves_nothing() {
        assert_eq!(is_clean("## main\n"), Some(true));
        assert_eq!(is_clean("## main...origin/main\n M a.txt\n"), Some(false));
        assert_eq!(is_clean(""), None);
        assert_eq!(is_clean(" M a.txt\n"), None);
    }

    #[tokio::test]
    async fn a_worktree_git_does_not_know_or_that_is_locked_is_only_a_part() {
        for hook in [
            "rm -rf \"$(git rev-parse --absolute-git-dir)\"; exit 1",
            "git worktree lock .; exit 1",
        ] {
            let fixture = Fixture::new(hook);
            let added = fixture.add(branch("task"), false).await;
            assert_eq!(added, Err(Some(WorktreeLeft::Partial)), "{hook}");
            assert!(fixture.repository.exists("tree/first.txt"));
        }
    }

    /// A repository whose hook fails, over these programs.
    fn fixture_over(programs: std::sync::Arc<Programs>) -> Fixture {
        let mut fixture = Fixture::new("exit 1");
        let disk = FaultyDisk::default();
        fixture.worktrees = fake_worktrees_starting(programs, Platform::current(), disk).worktrees;
        fixture
    }

    #[tokio::test]
    async fn a_status_that_names_no_branch_leaves_what_is_there_unknown() {
        let cut_short = Programs::playing(|command| {
            let is_status = command.contains("status --porcelain --branch");
            is_status.then(|| Played::Prints(String::new()))
        });
        let fixture = fixture_over(cut_short);
        let added = fixture.add(branch("task"), false).await;
        assert_eq!(added, Err(Some(WorktreeLeft::Unknown)));
        assert!(fixture.repository.exists("tree/first.txt"));
    }

    #[tokio::test]
    async fn an_add_without_a_git_says_nothing_of_the_folder() {
        let fixture = fixture_over(Programs::without(|command| command.contains(" add ")));
        let path = fixture.repository.at("tree");
        let args = ["worktree", "add", "-b", "task", &path, "main"].map(str::to_owned);
        let add = WorktreeAdd {
            worktree_path: &path,
            args: &args,
            expected: branch("task"),
            reuses_empty_folder: false,
            signal: None,
        };
        let git = fixture.git().await;
        let added = fixture.worktrees.add_worktree(&git, add).await;
        let error = added.unwrap_err();
        assert!(!matches!(error, GitError::Command(_)), "{error:?}");
        assert!(error.to_string().contains("ENOENT"), "{error}");
        assert!(!fixture.repository.exists("tree"));
    }

    /// The hook of a tag's checkout went on to another commit.
    #[tokio::test]
    async fn a_checkout_fails_when_head_is_at_another_commit() {
        let fixture = Fixture::new("");
        let repository = &fixture.repository;
        repository.git(&["tag", "v1"]);
        repository.commit_file("second");
        fixture.hook("git update-ref --no-deref HEAD main; exit 1");
        let git = fixture.git().await;
        let folder = repository.path();
        assert!(check_out_ref(&git, &folder, "v1", false).await.is_err());
        let head = repository.git(&["rev-parse", "HEAD"]);
        assert_eq!(head, repository.git(&["rev-parse", "main"]));
    }

    #[test]
    fn only_windows_is_told_to_take_long_paths() {
        let told = long_paths_command_config(Platform::Windows);
        assert_eq!(told, ["-c", "core.longpaths=true"]);
        for platform in [Platform::MacOs, Platform::Linux] {
            assert_eq!(long_paths_command_config(platform), [""; 0]);
        }
    }
}
