//! Where a branch is checked out, and whether a commit is on it, as git says it: a real repository in a folder of
//! its own.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteGitUnavailableError, RemoteLineCount,
    RemoteWorkingFile,
};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitError, GitParts};
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::removal::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, WorktreesParts};
use kangentic_pr::registry::WorktreePullRequests;
use serde_json::{Map, Value};

use crate::app::{BranchReadError, Branches};

use super::world::on_one_thread;

struct StillClock;

impl Clock for StillClock {
    fn now_ms(&self) -> i64 {
        0
    }
}

/// What the worktrees have of the app. A read of a branch asks none of it to do anything.
struct Unasked;

impl Telemetry for Unasked {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}

    fn report_handled_error(&self, _: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Unasked {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        false
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl AppFiles for Unasked {
    fn read_file_tracked<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        unreachable!("no file is read")
    }

    fn open_read_blocking_rename<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        unreachable!("no file is opened")
    }

    fn safe_write_json(&self, _: &str, _: &Value, _: &'static str) -> bool {
        unreachable!("no file is written")
    }
}

impl WorktreeProcesses for Unasked {
    fn reap<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        unreachable!("no process is ended")
    }

    fn holders<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        unreachable!("no process is looked for")
    }
}

impl DirectoryMoves for Unasked {
    fn rename_with_retry<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>> {
        unreachable!("no folder is moved")
    }

    fn is_transient(&self, _: &str) -> bool {
        unreachable!("no folder is moved")
    }
}

/// A host whose git fails in one of two ways.
struct FailingHost {
    is_reachable: bool,
}

impl FailingHost {
    fn failure<'a, T: Send + 'a>(&self) -> RemoteAnswer<'a, T> {
        let error = if self.is_reachable {
            GitError::Plain(PlainError::new("The host's git broke."))
        } else {
            GitError::RemoteUnavailable(RemoteGitUnavailableError::new(
                "The host did not answer.",
                None,
            ))
        };
        Box::pin(async move { Err(error) })
    }
}

impl RemoteGitRunner for FailingHost {
    fn run<'a>(
        &'a self,
        _: &'a [String],
        _: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        self.failure()
    }

    fn read_object<'a>(
        &'a self,
        _: &'a str,
        _: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        self.failure()
    }

    fn read_working_file<'a>(&'a self, _: &'a str, _: u64) -> RemoteAnswer<'a, RemoteWorkingFile> {
        self.failure()
    }

    fn count_untracked<'a>(&'a self, _: &'a [String]) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        self.failure()
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        self.failure()
    }
}

/// The app's worktrees on this disk.
fn worktrees() -> Worktrees {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    let policy = |options| UtilityRestartPolicy::new(options, Arc::new(Unasked), Arc::default());
    let git = Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| None),
        look_up: look_up_on_path(files.clone(), Arc::new(process_environment), platform),
        clock: Arc::new(StillClock),
        reports: Arc::new(Unasked),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
        line_count_policy: policy(line_count_policy_options()),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    });
    let disk: Arc<dyn WorktreeDisk> = files;
    Worktrees::new(WorktreesParts {
        git,
        pull_requests: Arc::new(WorktreePullRequests::default()),
        directory_moves: Arc::new(Unasked),
        app_files: Arc::new(Unasked),
        processes: Arc::new(Unasked),
        telemetry: Arc::new(Unasked),
        copy_client: Arc::new(WorktreeCopyClient::new(
            Arc::new(|| Err(PlainError::new("no worker"))),
            policy(worktree_copy_policy_options()),
            disk.clone(),
            platform,
        )),
        disk,
        worktree_folders_of: |_| HashSet::new(),
    })
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=dev",
            "-c",
            "user.email=dev@example.com",
            "-c",
            "commit.gpgsign=false",
            // A newer git prunes worktrees behind a commit, and takes one that is only half made.
            "-c",
            "maintenance.auto=false",
        ])
        .args(arguments)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A move to a branch that another folder holds is refused with that folder, so it has to be the right one.
#[test]
fn a_branch_is_found_in_the_folder_that_has_it_checked_out() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir(&project).unwrap();
    git(&project, &["init", "-b", "main"]);
    // A folder that is not there, so that no hook of this computer's own settings runs.
    git(&project, &["config", "core.hooksPath", "no-hooks"]);
    git(&project, &["commit", "--allow-empty", "-m", "one"]);
    git(&project, &["branch", "free"]);
    git(&project, &["worktree", "add", "-b", "side", "../side"]);
    git(
        &root.path().join("side"),
        &["commit", "--allow-empty", "-m", "two"],
    );
    let first = git(&project, &["rev-parse", "HEAD"]);
    let second = git(&project, &["rev-parse", "side"]);
    let path = project.to_string_lossy().into_owned();
    let plain = root.path().to_string_lossy().into_owned();

    on_one_thread(async {
        let branches = worktrees();
        let held = branches.checked_out_at(&path, "side").await.unwrap();
        assert!(held.as_deref().unwrap().ends_with("side"), "{held:?}");
        assert_eq!(branches.checked_out_at(&path, "free").await, Ok(None));
        // A folder without git holds no branch.
        assert_eq!(branches.checked_out_at(&plain, "main").await, Ok(None));

        assert!(branches.is_on_branch(&path, first).await);
        assert!(!branches.is_on_branch(&path, second).await);
    });
}

/// A host that does not answer is told apart from git that failed, because only the first is worth a second try.
#[test]
fn a_host_that_does_not_answer_is_not_a_git_that_failed() {
    let expected = [
        (
            false,
            BranchReadError::HostUnavailable("The host did not answer.".to_owned()),
        ),
        (
            true,
            BranchReadError::Failed("The host's git broke.".to_owned()),
        ),
    ];
    let project = tempfile::tempdir().unwrap();
    let project = project.path().to_string_lossy().into_owned();
    on_one_thread(async {
        for (is_reachable, error) in expected {
            let branches = worktrees();
            branches
                .git()
                .set_remote_git_resolver(Some(Arc::new(move |_| {
                    Some(Arc::new(FailingHost { is_reachable }) as Arc<dyn RemoteGitRunner>)
                })));
            let answer = branches.checked_out_at(&project, "main").await;
            assert_eq!(answer, Err(error));
        }
    });
}
