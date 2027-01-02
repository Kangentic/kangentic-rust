//! The app's own worktrees and git, over the real disk in a temp folder: what goes of a host's mirrors, and what
//! the messages about git hand on.

use std::collections::HashSet;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::process::git_detector::GitDetector;
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteLineCount, RemoteWorkingFile,
};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::git::local_only_commits::PullRequests;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::state::work_state::{
    CreatePullRequestAvailability, PullRequestHeadLocation,
};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, WorktreesParts};
use kangentic_shared_types::PRState;
use serde_json::{Map, Value, json};

use crate::ssh_hosts::remove_home_mirrors;
use crate::system::git::{AppProjectGit, ProjectGit};

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_766_480_887_654
    }
}

struct Unasked;

impl Telemetry for Unasked {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}
    fn report_handled_error(&self, _: HandledError) {}
    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Unasked {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        unreachable!("{error}")
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl PullRequests for Unasked {
    fn state_by_number<'a>(
        &'a self,
        _: &'a str,
        _: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>> {
        unreachable!()
    }
    fn is_foreign_to<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, bool> {
        unreachable!()
    }
    fn create_availability<'a>(
        &'a self,
        _: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability> {
        unreachable!()
    }
    fn head_location<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        unreachable!()
    }
}

impl DirectoryMoves for Unasked {
    fn rename_with_retry<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>> {
        unreachable!()
    }
    fn is_transient(&self, _: &str) -> bool {
        false
    }
}

impl AppFiles for Unasked {
    fn read_file_tracked<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        unreachable!()
    }
    fn open_read_blocking_rename<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        unreachable!()
    }
    fn safe_write_json(&self, _: &str, _: &Value, _: &'static str) -> bool {
        unreachable!()
    }
}

/// No process is looked for and none is ended.
impl WorktreeProcesses for Unasked {
    fn reap<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        Box::pin(async { Vec::new() })
    }
    fn holders<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        Box::pin(async { Vec::new() })
    }
}

/// The app's worktrees, whose search for programs reads this environment.
fn worktrees_reading(environment: ReadEnvironment) -> Worktrees {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    let policy = |options| UtilityRestartPolicy::new(options, Arc::new(Unasked), Arc::default());
    let git = Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: files.clone(),
        platform,
        environment: environment.clone(),
        current_directory: Arc::new(|| None),
        look_up: look_up_on_path(files, environment, platform),
        clock: Arc::new(FixedClock),
        reports: Arc::new(Unasked),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
        line_count_policy: policy(line_count_policy_options()),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    });
    let disk: Arc<dyn WorktreeDisk> = Arc::new(SystemFiles);
    Worktrees::new(WorktreesParts {
        git,
        disk: Arc::clone(&disk),
        pull_requests: Arc::new(Unasked),
        directory_moves: Arc::new(Unasked),
        app_files: Arc::new(Unasked),
        processes: Arc::new(Unasked),
        telemetry: Arc::new(Unasked),
        copy_client: Arc::new(WorktreeCopyClient::new(
            Arc::new(|| Err(PlainError::new("no worker"))),
            policy(worktree_copy_policy_options()),
            disk,
            platform,
        )),
        worktree_folders_of: |_| HashSet::new(),
    })
}

fn worktrees() -> Worktrees {
    worktrees_reading(Arc::new(process_environment))
}

/// A temp folder by its real path, with a space in its name.
fn folder() -> (tempfile::TempDir, String) {
    let folder = tempfile::Builder::new()
        .prefix("ein ordner ")
        .tempdir()
        .unwrap();
    let path = SystemFiles
        .real_path(folder.path().to_str().unwrap())
        .unwrap();
    (folder, path)
}

#[tokio::test]
async fn the_mirror_of_a_removed_host_goes_with_all_in_it_and_no_other_does() {
    let (folder, _) = folder();
    let path = |relative: &str| folder.path().join(relative);
    for file in ["gone/deep/er/a.txt", "gone/b.txt", "kept/a.txt"] {
        std::fs::create_dir_all(path(file).parent().unwrap()).unwrap();
        std::fs::write(path(file), "x").unwrap();
    }
    let remove = remove_home_mirrors(worktrees());
    let gone = path("gone").to_string_lossy().into_owned();
    remove(&gone).await.unwrap();
    assert!(!path("gone").exists());
    assert!(path("kept/a.txt").exists());
    // A host that never had a mirror has nothing to remove.
    remove(&gone).await.unwrap();
    // What the disk refuses is told.
    let refused = format!("{}\0", path("kept").to_string_lossy());
    remove(&refused).await.unwrap_err();
    assert!(path("kept/a.txt").exists());
}

/// A host's git, which is asked nothing here.
struct FarGit;

impl RemoteGitRunner for FarGit {
    fn run<'a>(
        &'a self,
        _: &'a [String],
        _: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        unreachable!()
    }
    fn read_object<'a>(
        &'a self,
        _: &'a str,
        _: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        unreachable!()
    }
    fn read_working_file<'a>(&'a self, _: &'a str, _: u64) -> RemoteAnswer<'a, RemoteWorkingFile> {
        unreachable!()
    }
    fn count_untracked<'a>(&'a self, _: &'a [String]) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        unreachable!()
    }
    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        unreachable!()
    }
}

fn project_git(worktrees: Worktrees) -> AppProjectGit {
    AppProjectGit {
        detector: Rc::new(GitDetector::new(worktrees.git().clone())),
        worktrees,
    }
}

#[test]
fn a_project_is_on_a_host_when_git_runs_it_there() {
    let worktrees = worktrees();
    let git = project_git(worktrees.clone());
    assert!(!git.is_on_host("/far/project"));
    worktrees
        .git()
        .set_remote_git_resolver(Some(Arc::new(|directory| {
            (directory == "/far/project").then(|| Arc::new(FarGit) as Arc<dyn RemoteGitRunner>)
        })));
    assert!(git.is_on_host("/far/project"));
    assert!(!git.is_on_host("/near/project"));
}

// runs-here: it starts only git, which names its version.
#[tokio::test]
async fn a_forced_look_for_git_looks_again() {
    let is_hidden = Arc::new(AtomicBool::new(false));
    let hidden = is_hidden.clone();
    let git = project_git(worktrees_reading(Arc::new(move || {
        if hidden.load(Ordering::Relaxed) {
            Default::default()
        } else {
            process_environment()
        }
    })));
    assert!(git.detect().await.found);
    is_hidden.store(true, Ordering::Relaxed);
    assert!(git.detect().await.found, "what was found is remembered");
    git.forget_found();
    assert!(!git.detect().await.found);
}

fn run_git(folder: &str, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

// runs-here: it starts only git, on folders of this test.
#[tokio::test]
async fn a_tag_that_only_origin_has_is_fetched_when_that_is_asked() {
    let (_origin, origin) = folder();
    let (_project, project) = folder();
    run_git(&origin, &["init", "-q", "--bare"]);
    run_git(&project, &["init", "-q", "-b", "main"]);
    run_git(&project, &["config", "user.email", "dev@example.com"]);
    run_git(&project, &["config", "user.name", "Dev"]);
    run_git(&project, &["config", "commit.gpgsign", "false"]);
    run_git(&project, &["config", "tag.gpgsign", "false"]);
    // A newer git prunes worktrees behind a commit, and takes one that is only half made.
    run_git(&project, &["config", "maintenance.auto", "false"]);
    run_git(&project, &["commit", "-q", "--allow-empty", "-m", "first"]);
    run_git(&project, &["remote", "add", "origin", &origin]);
    run_git(&project, &["tag", "v9"]);
    run_git(&project, &["push", "-q", "origin", "main", "v9"]);
    run_git(&project, &["tag", "-d", "v9"]);

    let git = project_git(worktrees());
    let here = json!(git.resolve_ref(&project, "v9").await);
    assert_eq!(here["ok"], false, "{here}");
    let fetched = json!(git.resolve_ref_and_fetch_tag(&project, "v9").await.unwrap());
    assert_eq!(fetched["ok"], true, "{fetched}");
    assert_eq!(fetched["kind"], "tag");
}
