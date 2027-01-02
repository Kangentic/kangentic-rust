//! The app's own worktrees behind `task_git`, on a real repository in a temp folder. What a task's start does with
//! them is in `task_git.rs`, and what their functions answer is proven in `kangentic-git-worktrees`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::Platform;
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
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteLineCount, RemoteWorkingFile,
};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::create::spare_worktree::SpareWorktreePool;
use kangentic_git_worktrees::disk::{DiskError, LinkKind, WorktreeDisk};
use kangentic_git_worktrees::git::git_queue::{GitQueuePriority, GitWaitProgress};
use kangentic_git_worktrees::git::local_only_commits::PullRequests;
use kangentic_git_worktrees::git::remote_worktree::{
    RemotePendingChanges, RemoteWorktreeAnswer, RemoteWorktreeBackend, RemoteWorktreeOwnership,
    RemoteWorktreeRemoval, WorktreeOwner,
};
use kangentic_git_worktrees::removal::removal_block::RemovalBlock;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeProcesses, WorktreeRemovalOptions,
};
use kangentic_git_worktrees::state::work_state::{
    CreatePullRequestAvailability, PullRequestHeadLocation,
};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktree_manager::{
    CreationOptions, EnsureWorktreeResult, WorktreeGitConfig, WorktreeSkip,
};
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};
use kangentic_shared_types::{PRState, ProjectFolderLeft, Task, WorktreeSkipReason};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::bench::Bench;
use super::cases;
use super::world::FakeApp;
use crate::agents::agent_spawn::CommitReads;
use crate::app::Failure;
use crate::cleanup::task_cleanup::outside::RemovableWorktrees;
use crate::projects::project_folder_removal::{
    ProjectFolderRemoval, ProjectFolderRemover, ProjectFolders, WorktreeFolders,
};
use crate::worktrees::task_git::outside::{
    BranchPlace, LockRequest, SpareClaims, TaskWorktrees, Told, place_one_by_one,
};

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
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        // A copy that stays is told at once, and the removal of the whole folder comes after it.
        assert_eq!(details.tags["stage"], "removed_delete", "{error}");
        true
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
    git_reads: Git,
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
            git: git.clone(),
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
            git_reads: git,
        };
        project.git(&["init", "-q", "-b", "main"]);
        // Without this the user's own hooks would run, when their settings name a folder of them.
        let no_hooks = format!("{}/.git/no-hooks", project.path);
        project.git(&["config", "core.hooksPath", &no_hooks]);
        project.git(&["config", "user.email", "dev@example.com"]);
        project.git(&["config", "user.name", "Dev"]);
        project.git(&["config", "commit.gpgsign", "false"]);
        // A newer git prunes worktrees behind a commit, and takes one that is only half made.
        project.git(&["config", "maintenance.auto", "false"]);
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
                && worktrees.has_commits(&project.path).await.unwrap()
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

/// `preferredBranchStartPoint`: a new branch is cut from origin, unless the branch here has all of it and more.
/// A branch the caller found missing here stays missing.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_new_branch_is_cut_from_the_newer_of_here_and_origin() {
    let project = Project::new();
    project.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    for (branch, here, origin) in [
        ("level", Some("HEAD"), Some("HEAD")),
        ("ahead", Some("HEAD"), Some("HEAD~1")),
        ("behind", Some("HEAD~1"), Some("HEAD")),
        ("only-here", Some("HEAD"), None),
        ("only-there", None, Some("HEAD")),
    ] {
        if let Some(here) = here {
            project.git(&["branch", branch, here]);
        }
        if let Some(origin) = origin {
            let reference = format!("refs/remotes/origin/{branch}");
            project.git(&["update-ref", &reference, origin]);
        }
    }
    let head = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let before = project.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    run(async {
        let worktrees = project.worktrees();
        for (branch, local_sha, start) in [
            ("level", Some(head.clone()), Some("origin/level")),
            ("ahead", Some(head.clone()), Some("refs/heads/ahead")),
            ("behind", Some(before), Some("origin/behind")),
            (
                "only-here",
                Some(head.clone()),
                Some("refs/heads/only-here"),
            ),
            ("only-there", None, Some("origin/only-there")),
            ("ahead", None, Some("origin/ahead")),
            ("nowhere", None, None),
        ] {
            let found = worktrees
                .preferred_start_point(&project.path, branch, local_sha)
                .await;
            assert_eq!(found.as_deref(), start, "{branch}");
        }
    });
}

/// The removal of a worktree stops the setup script that still runs in it.
// runs-here: no process is started but git, in a temp folder
#[test]
fn a_setup_script_in_the_background_can_be_stopped_until_it_is_done() {
    let project = Project::new();
    let worktree = Platform::current().join(&[&project.path, ".kangentic", "worktrees", "7"]);
    let controller = CancellationToken::new();
    let held = project
        .worktrees()
        .register_background_setup(&worktree, controller.clone());
    assert!(!controller.is_cancelled());
    assert!(project.worktrees.abort_worktree_setup(&worktree));
    assert!(controller.is_cancelled());
    drop(held);
    assert!(!project.worktrees.abort_worktree_setup(&worktree));
}

/// What an earlier try left of its installed packages is cleared before the worktree is made again, and that is told.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_leftover_worktree_folder_loses_its_packages_and_the_start_says_it_makes_one() {
    let (project, mut task) = (Project::new(), a_task());
    task.worktree_folder = Some("7".to_owned());
    let module = project
        .folder
        .path()
        .join(".kangentic/worktrees/7/node_modules/x/index.js");
    std::fs::create_dir_all(module.parent().unwrap()).unwrap();
    std::fs::write(&module, "x").unwrap();
    let told: Rc<RefCell<Vec<String>>> = Rc::default();
    run(async {
        let hear = Rc::clone(&told);
        let on_progress = Rc::new(move |phase: &str| hear.borrow_mut().push(phase.to_owned()));
        project
            .worktrees()
            .prepare_stale_worktree(&task, &project.path, true, Some(on_progress))
            .await;
    });
    assert!(!module.exists());
    assert_eq!(*told.borrow(), ["creating-worktree"]);
}

/// A spare worktree that no longer fits is taken out of the project.
// runs-here: the only process is git, in a temp folder
#[test]
fn discarding_a_spare_removes_it_and_leaves_the_other_worktrees() {
    let project = Project::new();
    let [spare, other] = ["spare", "other"]
        .map(|name| Platform::current().join(&[&project.path, ".kangentic", "worktrees", name]));
    for (path, branch) in [(&spare, "kept-branch"), (&other, "other-branch")] {
        project.git(&["worktree", "add", "-q", "-b", branch, path]);
    }
    let pool = SpareWorktreePool::new(project.worktrees.clone());
    run(async {
        let spares: &dyn SpareClaims = &pool;
        spares.discard(&project.path, &spare).await.unwrap();
    });
    assert!(!std::path::Path::new(&spare).exists());
    assert!(std::path::Path::new(&other).exists());
    // Git keeps no record of it either, so its branch is free for a new worktree.
    let listed = project.git(&["worktree", "list", "--porcelain"]);
    assert!(!listed.contains("kept-branch"), "{listed}");
    assert!(listed.contains("other-branch"), "{listed}");
}

/// The folders that were set aside to be deleted.
fn set_aside(project: &Project) -> Vec<std::path::PathBuf> {
    let aside = std::path::Path::new(&project.path)
        .join(".kangentic")
        .join("removed-worktrees");
    match std::fs::read_dir(aside) {
        Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    }
}

/// A move to Done takes the folder out of the way first and deletes it afterwards. Work that was never
/// committed is in the folder that was set aside, and goes with the deletion.
// runs-here: no process is started but git, in a temp folder
#[test]
fn a_worktree_set_aside_leaves_its_place_at_once_and_is_deleted_afterwards() {
    let project = Project::new();
    let worktree =
        Platform::current().join(&[&project.path, ".kangentic", "worktrees", "done-task"]);
    project.git(&["worktree", "add", "-q", "-b", "done-branch", &worktree]);
    std::fs::write(std::path::Path::new(&worktree).join("work.txt"), "work").unwrap();
    run(async {
        let removable: &dyn RemovableWorktrees = &project.worktrees;
        let remover = removable.remover(&project.path).await.unwrap();
        let options = WorktreeRemovalOptions::of(WorktreeOwner {
            id: "done-task".to_owned(),
            branch: Some("done-branch".to_owned()),
        });
        assert!(remover.move_aside(&worktree, &options).await.unwrap());
        assert!(!std::path::Path::new(&worktree).exists());
        let kept = set_aside(&project);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert!(kept[0].join("work.txt").exists());

        removable.schedule_deletion(&project.path);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while !set_aside(&project).is_empty() {
            assert!(tokio::time::Instant::now() < deadline, "it was not deleted");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    // The branch stays, so that the task can have its worktree again.
    let branches = project.git(&["branch", "--format=%(refname:short)"]);
    assert!(branches.lines().any(|branch| branch == "done-branch"));
}

/// A removal waits for a creation of the same folder, so that it does not delete a worktree half made.
// runs-here: no process is started but git, in a temp folder
#[test]
fn a_removal_waits_until_the_folder_is_no_longer_being_made() {
    let project = Project::new();
    let worktree = Platform::current().join(&[&project.path, ".kangentic", "worktrees", "new"]);
    let hold = project.worktrees.try_hold_worktree_creation(&worktree);
    assert!(hold.is_some());
    run(async {
        let removable: &dyn RemovableWorktrees = &project.worktrees;
        let mut waiting = removable.wait_for_creation(&worktree);
        let early = tokio::time::timeout(Duration::from_millis(50), &mut waiting).await;
        assert!(early.is_err(), "it did not wait");
        drop(hold);
        tokio::time::timeout(Duration::from_secs(30), waiting)
            .await
            .expect("it ends when the creation does");
    });
}

/// A project that is on another computer, which says of every worktree that it is somebody else's.
#[derive(Default)]
struct OtherComputer {
    asked: Mutex<Vec<String>>,
}

impl RemoteWorktreeBackend for OtherComputer {
    fn ensure_worktree<'a>(
        &'a self,
        _: &'a Task,
        _: &'a WorktreeGitConfig,
        _: CreationOptions<'a>,
    ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult> {
        unreachable!("no worktree is made")
    }

    fn remove_worktree<'a>(
        &'a self,
        _: &'a str,
        _: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval> {
        unreachable!("no worktree is removed")
    }

    fn worktree_ownership<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("{worktree_path} {}", owner.id));
        Box::pin(async { Ok(RemoteWorktreeOwnership::NotOurs) })
    }

    fn pending_changes<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a WorktreeOwner>,
    ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges> {
        unreachable!("no changes are asked for")
    }
}

fn move_to(project: &Project, computer: &Arc<OtherComputer>) {
    let computer = Arc::clone(computer);
    project
        .worktrees
        .set_remote_worktree_resolver(Some(Arc::new(move |_| {
            Some(Arc::clone(&computer) as Arc<dyn RemoteWorktreeBackend>)
        })));
}

/// Whose a worktree is, is asked of the computer that has it. Nobody is asked about one that is here.
// runs-here: the only process is git, in a temp folder
#[test]
fn the_computer_that_has_a_worktree_says_whose_it_is() {
    let project = Project::new();
    let computer = Arc::new(OtherComputer::default());
    let owner = WorktreeOwner {
        id: "task-1".to_owned(),
        branch: None,
    };
    run(async {
        let removable: &dyn RemovableWorktrees = &project.worktrees;
        let here = removable.ownership(&project.path, "/w/7", &owner).await;
        assert_eq!(here.unwrap(), None);
        move_to(&project, &computer);
        let there = removable.ownership(&project.path, "/w/7", &owner).await;
        assert_eq!(there.unwrap(), Some(RemoteWorktreeOwnership::NotOurs));
    });
    assert_eq!(*computer.asked.lock().unwrap(), ["/w/7 task-1"]);
}

/// Git on the other computer, which has `main` only as origin's.
#[derive(Default)]
struct OnlyOnOrigin {
    ran: Mutex<Vec<String>>,
}

impl RemoteGitRunner for OnlyOnOrigin {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        _: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        self.ran.lock().unwrap().push(args.join(" "));
        let found = args.last().is_some_and(|name| name == "origin/main");
        let result = RemoteGitResult {
            code: if found { 0 } else { 128 },
            stdout: Vec::new(),
            stderr: if found {
                String::new()
            } else {
                "fatal: Needed a single revision".to_owned()
            },
        };
        Box::pin(async move { Ok(result) })
    }

    fn read_object<'a>(
        &'a self,
        object_name: &'a str,
        _: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        unreachable!("{object_name}")
    }

    fn read_working_file<'a>(
        &'a self,
        relative_path: &'a str,
        _: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        unreachable!("{relative_path}")
    }

    fn count_untracked<'a>(&'a self, _: &'a [String]) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        unreachable!("nothing is counted")
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        unreachable!("nothing is watched")
    }
}

/// Where a branch is, of a project on another computer, is what git there says. The stand-in folder here has its own
/// `main`, which counts for nothing.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_branch_of_a_project_on_another_computer_is_looked_for_there() {
    let project = Project::new();
    move_to(&project, &Arc::default());
    let there = Arc::new(OnlyOnOrigin::default());
    let reached = Arc::clone(&there);
    project
        .worktrees
        .git()
        .set_remote_git_resolver(Some(Arc::new(move |_| {
            Some(Arc::clone(&reached) as Arc<dyn RemoteGitRunner>)
        })));
    run(async {
        let place = project
            .worktrees()
            .place_of_branch(&project.path, "main")
            .await;
        assert_eq!(place, BranchPlace::OnOrigin);
    });
    assert_eq!(
        *there.ran.lock().unwrap(),
        ["rev-parse --verify main", "rev-parse --verify origin/main"]
    );
}

/// `holderTreeOf`: the report of a folder that would not go says whether a program this app started held it.
#[cfg(unix)]
#[test]
#[ignore = "needs the VM"]
fn a_folder_that_will_not_go_says_who_holds_it() {
    let project = Project::new();
    let folder = format!("{}/.kangentic", project.path);
    let who = || {
        // A new one each time, because a reaper keeps what it listed for a moment.
        let reaper = kangentic_git_core::process::zombie_reaper::ZombieReaper::new(
            project.worktrees.git(),
            std::process::id(),
        );
        let folders = WorktreeFolders {
            worktrees: project.worktrees.clone(),
            reaper: Arc::new(reaper),
        };
        run(async { folders.holder_tree(&folder).await })
    };
    assert_eq!(who(), "none");
    let mut holder = Command::new("sh")
        .args(["-c", "sleep 30; true", &format!("{folder}/server")])
        .spawn()
        .unwrap();
    let held = who();
    holder.kill().unwrap();
    holder.wait().unwrap();
    assert_eq!(held, "kangentic");
}

/// What a project leaves on the disk is gone after its removal, and only then does the app say so. The user's own files stay.
// runs-here: the only process is git, in a temp folder
#[test]
fn the_folder_of_a_removed_project_is_there_until_it_is_deleted() {
    let project = Project::new();
    let folder = format!("{}/.kangentic", project.path);
    std::fs::create_dir_all(format!("{folder}/sessions/one")).unwrap();
    std::fs::write(format!("{folder}/sessions/one/status.json"), "{}").unwrap();
    let own = format!("{}/notes.txt", project.path);
    std::fs::write(&own, "mine").unwrap();
    let folders = folders_of(&project);
    assert!(folders.exists(&folder));
    run(async { folders.remove(&folder, None).await }).unwrap();
    assert!(!folders.exists(&folder));
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "mine");
}

/// The app's own folders, and nobody looks for a program that holds one.
struct WithoutHolders(WorktreeFolders);

impl ProjectFolders for WithoutHolders {
    fn delete_removed_worktrees<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool> {
        self.0.delete_removed_worktrees(project_path)
    }

    fn clear_links<'a>(
        &'a self,
        worktree_path: &'a str,
        tries: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, bool> {
        self.0.clear_links(worktree_path, tries)
    }

    fn exists(&self, path: &str) -> bool {
        self.0.exists(path)
    }

    fn remove<'a>(
        &'a self,
        folder: &'a str,
        signal: Option<&'a CancellationToken>,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.0.remove(folder, signal)
    }

    fn holder_tree<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, &'static str> {
        Box::pin(async { "none" })
    }

    fn blocked_by<'a>(&'a self, error: &'a Failure) -> LocalBoxFuture<'a, RemovalBlock> {
        self.0.blocked_by(error)
    }
}

/// Takes every right to a folder away, and gives them back at the end, or the temp folder would stay.
struct Denied(String);

impl Denied {
    fn new(folder: &str) -> Self {
        let denied = Self(folder.to_owned());
        assert!(denied.set(if cfg!(windows) {
            "/inheritance:r"
        } else {
            "000"
        }));
        denied
    }

    fn set(&self, rights: &str) -> bool {
        let mut command = if cfg!(windows) {
            let mut icacls = Command::new("icacls");
            icacls.args([&self.0, rights]);
            icacls
        } else {
            let mut chmod = Command::new("chmod");
            chmod.args([rights, &self.0]);
            chmod
        };
        command.output().is_ok_and(|done| done.status.success())
    }
}

impl Drop for Denied {
    fn drop(&mut self) {
        let is_reset = self.set(if cfg!(windows) { "/reset" } else { "700" });
        // A second panic would end every other test too.
        assert!(is_reset || std::thread::panicking());
    }
}

fn folders_of(project: &Project) -> WorktreeFolders {
    let reaper = kangentic_git_core::process::zombie_reaper::ZombieReaper::new(
        project.worktrees.git(),
        std::process::id(),
    );
    WorktreeFolders {
        worktrees: project.worktrees.clone(),
        reaper: Arc::new(reaper),
    }
}

/// Removes `.kangentic` of the project as the app does, and passes over the 30 seconds of tries. The folder when it was
/// left, and what was reported. No paths: the worktrees could not be listed.
fn remove_kangentic(
    project: &Project,
    worktree_paths: Option<Vec<String>>,
) -> (Option<ProjectFolderLeft>, Vec<Value>) {
    let bench = Bench::new();
    let fake = FakeApp::new(&bench, serde_json::from_value(json!({})).unwrap());
    let remover = ProjectFolderRemover {
        folders: Rc::new(WithoutHolders(folders_of(project))),
        reports: fake.clone(),
        app: fake,
        timers: bench.timers.clone(),
        platform: Platform::current(),
    };
    let removal = ProjectFolderRemoval {
        project_path: project.path.clone(),
        worktree_paths_listed: worktree_paths.is_some(),
        worktree_paths: worktree_paths.unwrap_or_default(),
        reap_left_running: false,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let left = runtime.block_on(remover.remove(&removal, None));
    (left, bench.events())
}

fn names_in(folder: &str) -> Vec<String> {
    let mut names = SystemFiles.names_in(folder).unwrap();
    names.sort_unstable();
    names
}

/// One folder that nobody may enter used to keep the whole `.kangentic` of a deleted project.
// runs-here: the only processes are git and the system's tool for rights, in a temp folder
#[test]
fn a_denied_folder_of_a_removed_project_keeps_nothing_beside_it() {
    let project = Project::new();
    let kangentic = Platform::current().join(&[&project.path, ".kangentic"]);
    let at = |relative: &str| {
        let parts = std::iter::once(kangentic.as_str()).chain(relative.split('/'));
        Platform::current().join(&parts.collect::<Vec<_>>())
    };
    let write = |folder: &str, count: usize| {
        std::fs::create_dir_all(at(folder)).unwrap();
        for number in 0..count {
            std::fs::write(at(&format!("{folder}/{number}.txt")), "x").unwrap();
        }
    };
    let copy = "removed-worktrees/42-mabc123-0a1b2c";
    write(&format!("{copy}/cache"), 1);
    write(copy, 20);
    write(&format!("{copy}/src"), 3);
    write("worktrees/43/src", 12);
    write("sessions", 12);
    let denied = Denied::new(&at(&format!("{copy}/cache")));
    if std::fs::read_dir(at(&format!("{copy}/cache"))).is_ok() {
        // The administrator may read everything.
        return;
    }

    let (left, events) = remove_kangentic(&project, Some(vec![at("worktrees/43")]));

    let left = left.unwrap();
    assert_eq!(left.path, kangentic);
    assert_eq!(left.blocked_path, Some(at(&format!("{copy}/cache"))));
    assert_eq!(names_in(&kangentic), ["removed-worktrees"]);
    assert_eq!(names_in(&at("removed-worktrees")), ["42-mabc123-0a1b2c"]);
    assert_eq!(names_in(&at(copy)), ["cache"]);
    let [report] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(report[3]["step"], "delete_kangentic_folder");
    assert_eq!(report[4]["blocked_by"], "no_access");
    assert_eq!(report[4]["links_cleared"], "no");
    drop(denied);
    assert_eq!(names_in(&at(&format!("{copy}/cache"))), ["0.txt"]);
}

/// The worktrees could not be listed, so nothing took the link out before the folder goes.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_link_left_in_a_removed_project_is_not_gone_through() {
    let project = Project::new();
    let at = |relative: &str| {
        let parts = std::iter::once(project.path.as_str()).chain(relative.split('/'));
        Platform::current().join(&parts.collect::<Vec<_>>())
    };
    let package = at("node_modules/left-pad/index.js");
    std::fs::create_dir_all(at("node_modules/left-pad")).unwrap();
    std::fs::write(&package, "mine").unwrap();
    std::fs::create_dir_all(at(".kangentic/worktrees/43")).unwrap();
    let link = at(".kangentic/worktrees/43/node_modules");
    SystemFiles
        .make_link(&at("node_modules"), &link, LinkKind::Junction)
        .unwrap();

    let (left, events) = remove_kangentic(&project, None);

    assert!(left.is_none(), "{events:?}");
    assert!(!SystemFiles.exists(&at(".kangentic")));
    assert_eq!(std::fs::read_to_string(&package).unwrap(), "mine");
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn an_error_that_is_not_of_the_removal_says_nothing_of_what_kept_the_folder() {
    let folders = folders_of(&Project::new());
    let error: Failure = std::io::Error::other("another").into();
    assert_eq!(folders.blocked_by(&error).await, RemovalBlock::Other);
}

/// A program works in the folder itself. All in it goes.
// runs-here: the only process is git, in a temp folder
#[cfg(windows)]
#[test]
fn a_held_folder_of_a_removed_project_is_left_empty() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const ALL_BUT_DELETE: u32 = 0x3;
    let project = Project::new();
    let kangentic = Platform::current().join(&[&project.path, ".kangentic"]);
    std::fs::create_dir_all(format!(r"{kangentic}\sessions")).unwrap();
    std::fs::write(format!(r"{kangentic}\sessions\1.txt"), "x").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(ALL_BUT_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&kangentic)
        .unwrap();

    let (left, events) = remove_kangentic(&project, Some(Vec::new()));

    // The folder itself was held, and the user hears of that one already.
    assert_eq!(left.unwrap().blocked_path, None);
    drop(held);
    assert_eq!(names_in(&kangentic), [""; 0]);
    assert_eq!(events[0][4]["blocked_by"], "held");
    assert_eq!(events[0][4]["links_cleared"], "yes");
}

/// `readCommitsSince` for the recap of a start: the newest commits since a session ended, and how many older ones
/// are left out. What is no commit id is answered with nothing.
// runs-here: the only process is git, in a temp folder
#[test]
fn the_commits_since_a_session_are_read_from_the_repository() {
    let project = Project::new();
    let ended_at = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    project.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    project.git(&[
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "third, with a name \u{e4}",
    ]);
    run(async {
        let read = CommitReads::since(&project.git_reads, &project.path, &ended_at, 1);
        let since = read.await.unwrap();
        assert_eq!(since.omitted, 1);
        assert_eq!(since.commits.len(), 1);
        assert_eq!(since.commits[0].subject, "third, with a name \u{e4}");
        assert_eq!(since.commits[0].sha, since.head);
        let no_id = CommitReads::since(&project.git_reads, &project.path, "not-an-id", 1);
        assert_eq!(no_id.await, None);
    });
}
