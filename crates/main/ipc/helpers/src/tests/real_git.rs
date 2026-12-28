//! The app's own worktrees behind `task_git`, on a real repository in a temp folder. What a task's start does with
//! them is in `task_git.rs`, and what their functions answer is proven in `kangentic-git-worktrees`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::spawn_with_abort::ShellLaunch;
use kangentic_git_core::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::git_queue::{GitQueuePriority, GitWaitProgress};
use kangentic_git_worktrees::local_only_commits::PullRequests;
use kangentic_git_worktrees::work_state::{CreatePullRequestAvailability, PullRequestHeadLocation};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktree_manager::{
    EnsureWorktreeResult, WorktreeGitConfig, WorktreeSkip,
};
use kangentic_git_worktrees::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};
use kangentic_shared_types::{PRState, Task, WorktreeSkipReason};
use serde_json::{Map, Value};

use super::cases;
use crate::task_git::outside::{BranchPlace, LockRequest, TaskWorktrees, Told, place_one_by_one};

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_766_480_887_654
    }
}

struct NoTelemetry;

impl Telemetry for NoTelemetry {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}
    fn report_handled_error(&self, _: HandledError) {}
    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        unreachable!("{error}")
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct NoPullRequests;

impl PullRequests for NoPullRequests {
    fn state_by_number<'a>(
        &'a self,
        _: &'a str,
        _: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>> {
        unreachable!("a start asks for no pull request")
    }
    fn is_foreign_to<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, bool> {
        unreachable!("a start asks for no pull request")
    }
    fn create_availability<'a>(
        &'a self,
        _: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability> {
        unreachable!("a start asks for no pull request")
    }
    fn head_location<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        unreachable!("a start asks for no pull request")
    }
}

struct OneMove;

impl DirectoryMoves for OneMove {
    fn rename_with_retry<'a>(
        &'a self,
        from: &'a str,
        to: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>> {
        let disk: &dyn WorktreeDisk = &SystemFiles;
        let moved = disk.rename_path(from, to);
        Box::pin(async { moved })
    }
    fn is_transient(&self, _: &str) -> bool {
        false
    }
}

struct SmallFiles;

impl AppFiles for SmallFiles {
    fn read_file_tracked<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        let text =
            std::fs::read_to_string(path).map_err(|error| DiskError::new(&error, "open", path));
        Box::pin(async { text })
    }
    fn open_read_blocking_rename<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn safe_write_json(&self, path: &str, value: &Value, _: &'static str) -> bool {
        std::fs::write(path, value.to_string()).is_ok()
    }
}

/// No process is looked for and none is ended.
struct NoProcesses;

impl WorktreeProcesses for NoProcesses {
    fn reap<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        Box::pin(async { Vec::new() })
    }
    fn holders<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        Box::pin(async { Vec::new() })
    }
}

/// A project with a repository, and the app's worktrees over the real disk and git.
struct Project {
    folder: tempfile::TempDir,
    path: String,
    worktrees: Worktrees,
}

impl Project {
    fn new() -> Self {
        let platform = Platform::current();
        let folder = tempfile::tempdir().unwrap();
        let path = SystemFiles
            .real_path(folder.path().to_str().unwrap())
            .unwrap();
        let files = Arc::new(SystemFiles);
        let policy =
            |options| UtilityRestartPolicy::new(options, Arc::new(NoTelemetry), Arc::default());
        let git = Git::new(GitParts {
            off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
            files: files.clone(),
            platform,
            environment: Arc::new(process_environment),
            current_directory: Arc::new(|| None),
            look_up: look_up_on_path(files, Arc::new(process_environment), platform),
            clock: Arc::new(FixedClock),
            reports: Arc::new(NoReports),
            start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
            line_count_policy: policy(line_count_policy_options()),
            resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
                file: command.to_owned(),
                args: Vec::new(),
                shell: true,
            }),
        });
        let disk: Arc<dyn WorktreeDisk> = Arc::new(SystemFiles);
        let worktrees = Worktrees::new(WorktreesParts {
            git,
            disk: Arc::clone(&disk),
            pull_requests: Arc::new(NoPullRequests),
            directory_moves: Arc::new(OneMove),
            app_files: Arc::new(SmallFiles),
            processes: Arc::new(NoProcesses),
            telemetry: Arc::new(NoTelemetry),
            copy_client: Arc::new(WorktreeCopyClient::new(
                Arc::new(|| Err(PlainError::new("no worker"))),
                policy(worktree_copy_policy_options()),
                disk,
                platform,
            )),
            worktree_folders_of: |_| HashSet::new(),
        });
        let project = Self {
            folder,
            path,
            worktrees,
        };
        project.git(&["init", "-q", "-b", "main"]);
        project.git(&["config", "user.email", "dev@example.com"]);
        project.git(&["config", "user.name", "Dev"]);
        project.git(&["config", "commit.gpgsign", "false"]);
        project.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        project
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(self.folder.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn worktrees(&self) -> &dyn TaskWorktrees {
        &self.worktrees
    }
}

fn a_task() -> Task {
    let mut task: Task = cases("running-work")[0].argument(0);
    (task.worktree_path, task.worktree_folder, task.branch_name) = (None, None, None);
    task
}

/// Runs work on the real clock, which git needs.
fn run<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(work)
}

fn request(label: &str, waits: &Rc<RefCell<Vec<GitWaitProgress>>>) -> LockRequest {
    let waits = Rc::clone(waits);
    LockRequest {
        priority: GitQueuePriority::User,
        label: label.to_owned(),
        on_wait_progress: Some(Rc::new(move |progress| waits.borrow_mut().push(progress))),
    }
}

/// Places are taken when they are asked for, and a place that is dropped lets the next one in.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_project_does_one_piece_of_git_work_at_a_time() {
    let (project, waits) = (Project::new(), Rc::default());
    let soon = Duration::from_millis(50);
    run(async {
        let first = project
            .worktrees()
            .lock(&project.path, request("first", &waits));
        let second = project
            .worktrees()
            .lock(&project.path, request("second", &waits));
        let mut third = project
            .worktrees()
            .lock(&project.path, request("third", &waits));
        let first = first.await.unwrap();
        assert!(
            tokio::time::timeout(soon, &mut third).await.is_err(),
            "it did not wait"
        );
        assert_eq!(
            waits.borrow().last().unwrap().running_label.as_deref(),
            Some("first")
        );
        drop(second);
        drop(first);
        drop(third.await.unwrap());
        let last = project
            .worktrees()
            .lock(&project.path, request("last", &waits));
        last.await.unwrap();
    });
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_tells_its_progress_before_its_answer() {
    let (project, task) = (Project::new(), a_task());
    let told: Rc<RefCell<Vec<String>>> = Rc::default();
    run(async {
        let worktrees = project.worktrees();
        assert!(!worktrees.is_on_host(&project.path));
        assert!(
            worktrees.is_git_repo(&project.path).await
                && worktrees.has_commits(&project.path).await
        );
        let hear = Rc::clone(&told);
        let told = Told {
            on_progress: Some(Rc::new(move |phase| {
                hear.borrow_mut().push(phase.to_owned())
            })),
            ..Told::default()
        };
        let config = WorktreeGitConfig {
            worktrees_enabled: true,
            default_base_branch: "main".to_owned(),
        };
        let manager = worktrees.manager(&project.path).await.unwrap();
        let EnsureWorktreeResult::Created(created) =
            manager.ensure(&task, &config, told).await.unwrap()
        else {
            panic!("no worktree was made")
        };
        let branch = ["rev-parse", "--abbrev-ref", "HEAD"];
        let of_the_worktree = worktrees
            .git(&created.worktree_path, &branch)
            .await
            .unwrap();
        assert_eq!(of_the_worktree.trim(), created.branch_name);
        let count = ["rev-list", "--count", "HEAD"];
        let commits = worktrees
            .git_briefly(&created.worktree_path, &count, None)
            .await;
        assert_eq!(commits.unwrap().trim(), "1");
    });
    assert_eq!(
        told.borrow().last().map(String::as_str),
        Some("creating-worktree")
    );
}

/// What the manager says on its own thread is heard before its answer. The first worktree of a project never says it.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_later_worktree_says_when_only_its_own_folder_is_left() {
    let project = Project::new();
    let said = Rc::new(Cell::new(0));
    run(async {
        let manager = project.worktrees().manager(&project.path).await.unwrap();
        let config = WorktreeGitConfig {
            worktrees_enabled: true,
            default_base_branch: "main".to_owned(),
        };
        for (id, times) in [("aaaa1111", 0), ("bbbb2222", 1)] {
            let mut task = a_task();
            task.id = id.to_owned();
            task.worktree_folder = Some(id.to_owned());
            let hear = Rc::clone(&said);
            let told = Told {
                on_own_folder: Some(Rc::new(move || hear.set(hear.get() + 1))),
                ..Told::default()
            };
            let made = manager.ensure(&task, &config, told).await.unwrap();
            assert!(matches!(made, EnsureWorktreeResult::Created(_)), "{made:?}");
            assert_eq!(said.get(), times, "{id}");
        }
    });
}

/// A worktree that is being made holds up nobody who works in the project's folder. A switch of its branch does.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_task_without_a_worktree_passes_other_worktrees_and_waits_for_a_branch_switch() {
    let (project, task, waits) = (Project::new(), a_task(), Rc::default());
    run(async {
        let worktrees = project.worktrees();
        let manager = worktrees.manager(&project.path).await.unwrap();
        let disabled = Some(WorktreeSkip::Because(WorktreeSkipReason::Disabled));
        assert_eq!(manager.skip_out_of_turn(&task, false).await, disabled);
        assert_eq!(
            manager.skip_out_of_turn(&task, true).await,
            None,
            "it gets one"
        );

        let hold = |label: &str| worktrees.lock(&project.path, request(label, &waits));
        let making = hold("create-worktree:other").await.unwrap();
        let waiting = hold("remove-worktree:other");
        assert_eq!(manager.skip_out_of_turn(&task, false).await, disabled);
        let switching = hold("checkout-branch:other");
        assert_eq!(
            manager.skip_out_of_turn(&task, false).await,
            None,
            "a switch waits"
        );
        drop((making, waiting));
        let switching = switching.await.unwrap();
        assert_eq!(
            manager.skip_out_of_turn(&task, false).await,
            None,
            "a switch runs"
        );
        drop(switching);

        let config = WorktreeGitConfig {
            worktrees_enabled: true,
            default_base_branch: "main".to_owned(),
        };
        let made = manager
            .ensure(&task, &config, Told::default())
            .await
            .unwrap();
        let EnsureWorktreeResult::Created(created) = made else {
            panic!("no worktree was made")
        };
        let mut placed = task.clone();
        placed.worktree_path = Some(created.worktree_path);
        for enabled in [true, false] {
            let skip = manager.skip_out_of_turn(&placed, enabled).await;
            assert_eq!(skip, None, "a worktree that is there keeps its turn");
        }
    });
}

/// One question to git, against those the original asks one after another.
// runs-here: the only process is git, in a temp folder
#[test]
fn finds_a_branch_and_what_origin_has_of_it() {
    let project = Project::new();
    project.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    project.git(&["branch", "level"]);
    project.git(&["branch", "only-here"]);
    project.git(&["tag", "level", "HEAD~1"]);
    for branch in ["level", "only-there", "with/slash"] {
        project.git(&[
            "update-ref",
            &format!("refs/remotes/origin/{branch}"),
            "HEAD",
        ]);
    }
    run(async {
        let worktrees = project.worktrees();
        for (branch, place) in [
            ("level", BranchPlace::Here),
            ("only-here", BranchPlace::Here),
            ("only-there", BranchPlace::OnOrigin),
            ("with/slash", BranchPlace::OnOrigin),
            ("nowhere", BranchPlace::Nowhere),
            ("--all", BranchPlace::Nowhere),
        ] {
            let found = worktrees.place_of_branch(&project.path, branch).await;
            assert_eq!(found, place, "{branch}");
            let as_the_original = place_one_by_one(worktrees, &project.path, branch).await;
            assert_eq!(found, as_the_original, "{branch}");
        }
    });
}
