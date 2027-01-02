//! `git-checks.ts`: whether a folder is a repository, and whether it has a commit. The original looks at the
//! disk on the spot. Here a look is awaited, because it blocks.

use std::sync::Arc;

use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{SLUG_LENGTH, slugify};

use crate::error::{Cause, GitError};
use crate::git::Git;
use crate::process::git_command_error::{GitCommandError, is_xcode_license_refusal};

pub use crate::worktree::kangentic_worktree_path::is_kangentic_worktree;

/// `EnsureGitRepoResult`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsureGitRepoResult {
    /// The folder is in a repository now.
    pub ok: bool,
    /// This call made it.
    pub created: bool,
    /// Why not, for the user.
    pub error: Option<String>,
}

impl EnsureGitRepoResult {
    const fn in_repository(created: bool) -> Self {
        Self {
            ok: true,
            created,
            error: None,
        }
    }

    fn failed(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            created: false,
            error: Some(error.into()),
        }
    }
}

impl Git {
    /// `isGitRepo(projectPath)`: it holds a `.git` itself.
    pub async fn is_git_repo(&self, project_path: &str) -> bool {
        let dot_git = self.platform().join(&[project_path, ".git"]);
        self.on_disk(move |files| files.exists(&dot_git)).await
    }

    /// `isProjectGitRepo(projectPath)`: a project on another computer always counts.
    pub async fn is_project_git_repo(&self, project_path: &str) -> bool {
        self.remote_git_runner_for(project_path).is_some() || self.is_git_repo(project_path).await
    }

    /// `isInsideGitCheckout(folder)`: it, or a folder above it, holds a `.git`.
    pub async fn is_inside_git_checkout(&self, folder: &str) -> bool {
        if self.remote_git_runner_for(folder).is_some() {
            return true;
        }
        let platform = self.platform();
        let mut current = platform.resolve(&[folder]);
        self.on_disk(move |files| {
            loop {
                if files.exists(&platform.join(&[&current, ".git"])) {
                    return true;
                }
                let parent = platform.dirname(&current);
                if parent == current {
                    return false;
                }
                current = parent;
            }
        })
        .await
    }

    /// `isInsideWorktree(projectPath)`: its `.git` is a file, as in a worktree.
    pub async fn is_inside_worktree(&self, project_path: &str) -> bool {
        let dot_git = self.platform().join(&[project_path, ".git"]);
        self.on_disk(move |files| {
            files
                .stat(&dot_git)
                .is_ok_and(|entry| entry.kind == EntryKind::File)
        })
        .await
    }

    /// `isInsideGitRepo(projectPath)`, which asks git.
    pub async fn is_inside_git_repo(&self, project_path: &str) -> bool {
        self.exec_git(project_path, &["rev-parse", "--show-toplevel"])
            .await
            .is_ok()
    }

    /// `hasCommits(projectPath)`
    ///
    /// # Errors
    /// When nobody has accepted the Xcode license. Git ran nothing then, and "none" would start the agent in the
    /// project's own folder.
    pub async fn has_commits(&self, project_path: &str) -> Result<bool, GitError> {
        let args = ["rev-parse", "--verify", "HEAD"];
        let error = match self.exec_git(project_path, &args).await {
            Ok(_) => return Ok(true),
            Err(error) => error,
        };
        if let ExecError::Failed(failure) = &error
            && let Some(exit_code) = failure.exit_code
        {
            let stderr = failure.stderr.clone();
            let cause = Some(Arc::new(error) as Cause);
            let refusal = GitCommandError::new("", stderr, exit_code, &args, cause);
            if is_xcode_license_refusal(&refusal) {
                return Err(refusal.into());
            }
        }
        // Git fails at a branch without a commit too, and that is the answer.
        Ok(false)
    }

    /// `ensureGitRepo(projectPath)`: makes the folder a repository, unless it is in one.
    pub async fn ensure_git_repo(&self, project_path: &str) -> EnsureGitRepoResult {
        let path = project_path.to_owned();
        let is_directory = self
            .on_disk(move |files| {
                if !files.exists(&path) {
                    return Ok(false);
                }
                files
                    .stat(&path)
                    .map(|entry| entry.kind == EntryKind::Directory)
            })
            .await;
        match is_directory {
            Ok(true) => {}
            Ok(false) => return EnsureGitRepoResult::failed("That folder no longer exists."),
            Err(_) => return EnsureGitRepoResult::failed("That folder could not be read."),
        }
        if self.is_git_repo(project_path).await || self.is_inside_git_repo(project_path).await {
            return EnsureGitRepoResult::in_repository(false);
        }
        // A git older than 2.28 has no `-b`.
        let on_main = ["init", "-b", "main"];
        if self.exec_git(project_path, &on_main).await.is_ok() {
            return EnsureGitRepoResult::in_repository(true);
        }
        match self.exec_git(project_path, &["init"]).await {
            Ok(_) => EnsureGitRepoResult::in_repository(true),
            Err(error) => EnsureGitRepoResult::failed(format!("Could not set up git. {error}")),
        }
    }
}

/// `isAutoGeneratedBranch(branchName, taskId, taskTitle)`: the app named the branch after this title. An older
/// version put the base in front, as a folder.
#[must_use]
pub fn is_auto_generated_branch(branch_name: &str, task_id: &str, task_title: &str) -> bool {
    let suffix = format!("-{}", js::first_units(task_id, 8));
    let Some(name) = branch_name.strip_suffix(&suffix) else {
        return false;
    };
    let slug = name.split_once('/').map_or(name, |(_, slug)| slug);
    if slug.contains('/') {
        return false;
    }
    let full_slug = match slugify(task_title, SLUG_LENGTH) {
        slug if slug.is_empty() => "task".to_owned(),
        slug => slug,
    };
    slug == "task" || (!slug.is_empty() && full_slug.starts_with(slug))
}

/// The cases of `tests/unit/ensure-git-repo.test.ts` and `git-checks-inside-checkout.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::PlainError;
    use crate::process::git_command_error::GitFailureCause;
    use crate::test_support::{
        FakeRemote, Repository, ScriptedFiles, fake_git, fake_git_on, fake_git_over, git_in,
        printed, real_git,
    };
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::utility_process::off_main_exec::ExecFailure;
    use kangentic_port_fixtures::load;
    use std::fs;

    #[test]
    fn knows_a_branch_the_app_named() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "auto-generated-branch") {
            case.assert_returns(&is_auto_generated_branch(
                &case.argument::<String>(0),
                &case.argument::<String>(1),
                &case.argument::<String>(2),
            ));
        }
    }

    #[tokio::test]
    async fn looks_for_a_checkout_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
        fs::create_dir_all(at("repository/.git")).unwrap();
        fs::create_dir_all(at("repository/packages/app")).unwrap();
        fs::create_dir_all(at("worktree")).unwrap();
        fs::write(at("worktree/.git"), "gitdir: /p/.git/worktrees/1\n").unwrap();
        let fake = fake_git_on(Platform::current());
        let git = &fake.git;
        for (name, repository, worktree, checkout) in [
            ("repository", true, false, true),
            ("worktree", true, true, true),
            ("repository/packages/app", false, false, true),
        ] {
            assert_eq!(git.is_git_repo(&at(name)).await, repository, "{name}");
            assert_eq!(git.is_inside_worktree(&at(name)).await, worktree, "{name}");
            assert_eq!(
                git.is_inside_git_checkout(&at(name)).await,
                checkout,
                "{name}"
            );
        }
        let nowhere = if cfg!(windows) {
            "C:\\no-such-folder\\p"
        } else {
            "/no-such-folder/p"
        };
        assert!(!git.is_inside_git_checkout(nowhere).await);
        assert!(!git.is_project_git_repo(nowhere).await);
        let _remote = FakeRemote::answering_for(git, nowhere);
        assert!(git.is_inside_git_checkout(nowhere).await);
        assert!(git.is_project_git_repo(nowhere).await);
    }

    /// Read as "no commits", a start skipped the worktree and ran the agent in the project's own folder.
    #[tokio::test]
    async fn a_start_hears_of_the_license_of_xcode_and_reads_the_rest_as_no_commits() {
        const LICENSE: &str = "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license'.\n";
        let says = |exit_code: Option<i64>, stderr: &str| {
            Err(ExecError::Failed(Box::new(ExecFailure {
                message: "Command failed: git".to_owned(),
                code: None,
                exit_code,
                killed: exit_code.is_none(),
                signal: None,
                stdout: String::new(),
                stderr: stderr.to_owned(),
                cmd: None,
            })))
        };
        let fake = fake_git();
        fake.answer(says(Some(69), LICENSE));
        let error = fake.git.has_commits("/p").await.unwrap_err();
        let GitError::Command(refusal) = &error else {
            panic!("{error:?}")
        };
        assert_eq!(refusal.git_cause, GitFailureCause::XcodeLicense);
        assert_eq!(
            (refusal.exit_code, refusal.git_subcommand.as_str()),
            (69, "rev-parse")
        );
        assert_eq!(error.to_string(), LICENSE);
        for (exit_code, stderr) in [
            (Some(128), "fatal: Needed a single revision\n"),
            (Some(69), "xcode-select: something else\n"),
            (None, LICENSE),
        ] {
            fake.answer(says(exit_code, stderr));
            assert!(!fake.git.has_commits("/p").await.unwrap(), "{stderr}");
        }

        // The way of a start, which first reads more than one name in one process.
        fake.answer(says(Some(69), LICENSE));
        let refuses = async {
            loop {
                for child in fake.processes.started() {
                    child.complains(LICENSE);
                    child.exits(69);
                    child.falls_silent();
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            base = fake.git.resolve_worktree_base("/p", None, "main", None) => {
                assert_eq!(base.unwrap_err().to_string(), LICENSE);
            }
            () = refuses => unreachable!(),
        }
    }

    // runs-here: it starts only git, in folders of its own.
    #[tokio::test]
    async fn makes_a_repository_only_where_there_is_none() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
        fs::create_dir_all(at("project/packages/sub")).unwrap();
        fs::write(at("project/keep.txt"), "original").unwrap();
        let git = real_git();
        assert!(!git.is_inside_git_repo(&at("project")).await);
        assert_eq!(
            git.ensure_git_repo(&at("project")).await,
            EnsureGitRepoResult::in_repository(true)
        );
        let head = git_in(
            &folder.path().join("project"),
            &["symbolic-ref", "--short", "HEAD"],
        );
        assert_eq!(head, "main\n");
        assert_eq!(
            fs::read_to_string(at("project/keep.txt")).unwrap(),
            "original"
        );
        assert!(!git.has_commits(&at("project")).await.unwrap());
        for inside in ["project", "project/packages/sub"] {
            assert_eq!(
                git.ensure_git_repo(&at(inside)).await,
                EnsureGitRepoResult::in_repository(false)
            );
        }
        assert!(!git.is_git_repo(&at("project/packages/sub")).await);
        for gone in ["missing", "project/keep.txt"] {
            assert_eq!(
                git.ensure_git_repo(&at(gone)).await,
                EnsureGitRepoResult::failed("That folder no longer exists.")
            );
        }

        let repository = Repository::new();
        repository.commit_file("one");
        assert!(git.has_commits(&repository.path()).await.unwrap());
    }

    #[tokio::test]
    async fn makes_none_in_a_folder_that_cannot_be_read() {
        let files = Arc::new(ScriptedFiles::holding(0, b"").shutting_after(1));
        let start = Arc::new(|| Err(PlainError::new("the test has no worker")));
        let fake = fake_git_over(Platform::current(), files, start);
        assert_eq!(
            fake.git.ensure_git_repo("folder").await,
            EnsureGitRepoResult::failed("That folder could not be read.")
        );
        assert!(fake.lines().is_empty());
    }

    #[tokio::test]
    async fn makes_one_with_an_old_git_too() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_str().unwrap();
        let fake = fake_git();
        let refuse = |message: &str| fake.answer(Err(ExecError::Other(message.to_owned())));
        refuse("not a repository");
        refuse("unknown switch");
        fake.answer(printed(""));
        assert_eq!(
            fake.git.ensure_git_repo(path).await,
            EnsureGitRepoResult::in_repository(true)
        );
        for _ in 0..3 {
            refuse("spawn git ENOENT");
        }
        assert_eq!(
            fake.git.ensure_git_repo(path).await,
            EnsureGitRepoResult::failed("Could not set up git. spawn git ENOENT")
        );
        let tries = [
            "git rev-parse --show-toplevel",
            "git init -b main",
            "git init",
        ];
        assert_eq!(fake.lines(), [tries, tries].concat());
    }
}
