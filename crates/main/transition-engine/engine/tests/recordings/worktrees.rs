//! The app's own worktrees under the cleanup, on a real repository in a temp folder. What the original does with
//! them is in `cleanup.rs` and `pruning.rs`, and what its functions answer is proven in `kangentic-git-worktrees`.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::BoxFuture;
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
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::create::worktree_task_mark::TASK_MARK_FILE;
use kangentic_git_worktrees::disk::{DiskError, LinkKind, WorktreeDisk};
use kangentic_git_worktrees::git::local_only_commits::PullRequests;
use kangentic_git_worktrees::removal::project_ownership::set_aside::{
    SET_ASIDE_RETENTION_MS, SetAsideKind,
};
use kangentic_git_worktrees::removal::project_ownership::{
    DatabaseFailure, OwnerDatabase, ProjectStanding, VerifiedOwnership,
};
use kangentic_git_worktrees::removal::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::state::work_state::{
    CreatePullRequestAvailability, PullRequestHeadLocation,
};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};
use kangentic_shared_types::{PRState, Task};
use kangentic_transition_engine::cleanup::cleanup_outside::{
    CleanupGit, CleanupWorktrees, DoneRemovals,
};
use kangentic_transition_engine::cleanup::cleanup_worktrees::ProjectWorktrees;
use kangentic_transition_engine::cleanup::resource_cleanup::ResourceCleanup;
use kangentic_transition_engine::resume::expired_recap_sources::GitRuns;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use serde_json::{Map, Value};

use super::cases;
use super::cleanup_world::{NOW_MS, SentReports, World};
use super::harness::{TestThread, Written, assert_written};

const REMOVAL_TIMEOUT: Duration = Duration::from_secs(30);

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        NOW_MS.cast_signed()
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

struct NoPullRequests;

impl PullRequests for NoPullRequests {
    fn state_by_number<'a>(
        &'a self,
        _: &'a str,
        _: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>> {
        unreachable!("a cleanup asks for no pull request")
    }
    fn is_foreign_to<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, bool> {
        unreachable!("a cleanup asks for no pull request")
    }
    fn create_availability<'a>(
        &'a self,
        _: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability> {
        unreachable!("a cleanup asks for no pull request")
    }
    fn head_location<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        unreachable!("a cleanup asks for no pull request")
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

/// A database with one task, which has never owned a folder.
struct OneTask(Task);

impl OwnerDatabase for OneTask {
    fn token(&self) -> Result<Option<String>, DatabaseFailure> {
        Ok(None)
    }
    fn set_token(&self, _: &str) -> Result<(), DatabaseFailure> {
        Ok(())
    }
    fn tasks(&self) -> Result<Vec<Task>, DatabaseFailure> {
        Ok(vec![self.0.clone()])
    }
    fn session_ids(&self) -> Result<Vec<String>, DatabaseFailure> {
        Ok(Vec::new())
    }
}

/// A project with a repository, and the app's worktrees over the real disk and git.
struct Project {
    folder: tempfile::TempDir,
    path: String,
    app: ProjectWorktrees,
    runs: Git,
    reports: Arc<SentReports>,
}

impl Project {
    fn new() -> Self {
        let platform = Platform::current();
        let folder = tempfile::tempdir().unwrap();
        let path = SystemFiles
            .real_path(folder.path().to_str().unwrap())
            .unwrap();
        let reports = Arc::new(SentReports::default());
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
            reports: Arc::clone(&reports) as _,
            start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
            line_count_policy: policy(line_count_policy_options()),
            resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
                file: command.to_owned(),
                args: Vec::new(),
                shell: true,
            }),
        });
        let disk: Arc<dyn WorktreeDisk> = Arc::new(SystemFiles);
        let runs = git.clone();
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
                Arc::clone(&disk),
                platform,
            )),
            worktree_folders_of: |_| HashSet::new(),
        });
        let project = Self {
            folder,
            path,
            app: ProjectWorktrees { worktrees, disk },
            runs,
            reports,
        };
        project.git(&["init", "-q", "-b", "main"]);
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

    /// A path below `.kangentic`, given with `/`.
    fn at(&self, relative: &str) -> String {
        let parts: Vec<&str> = [self.path.as_str(), ".kangentic"]
            .into_iter()
            .chain(relative.split('/'))
            .collect();
        Platform::current().join(&parts)
    }

    fn names_in(&self, relative: &str) -> Vec<String> {
        SystemFiles.names_in(&self.at(relative)).unwrap_or_default()
    }

    /// Adds a worktree that says which task it is.
    fn add_worktree(&self, name: &str, task_id: &str) -> String {
        let path = self.at(&format!("worktrees/{name}"));
        self.git(&["worktree", "add", "-q", "-b", name, &path]);
        let mark = Path::new(&self.path)
            .join(".git/worktrees")
            .join(name)
            .join(TASK_MARK_FILE);
        std::fs::write(mark, task_id).unwrap();
        path
    }

    fn knows_worktree(&self, name: &str) -> bool {
        self.git(&["worktree", "list", "--porcelain"])
            .contains(name)
    }

    async fn ownership(&self, task: &Task) -> VerifiedOwnership {
        std::fs::create_dir_all(self.at("")).unwrap();
        let database = self.at("project.db");
        let worktrees = &self.app.worktrees;
        let standing = worktrees.verify_project_ownership(
            &self.path,
            &database,
            Arc::new(OneTask(task.clone())),
        );
        match standing.await {
            ProjectStanding::Owned(ownership) => ownership,
            other => panic!("{other:?}"),
        }
    }
}

fn a_task() -> Task {
    cases("automation-task-view")[0].argument(0)
}

/// Runs work on the real clock, which git needs.
fn run<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(work)
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_of_a_finished_task_goes_when_it_is_its_turn() {
    let (project, task) = (Project::new(), a_task());
    let aside = project.add_worktree("1-moved", &task.id);
    let in_place = project.add_worktree("2-deleted", &task.id);
    run(async {
        let removals = project.app.removals(&project.path).await.unwrap();
        let work = removals.move_aside(&task, &aside, REMOVAL_TIMEOUT);
        assert!(Path::new(&aside).exists(), "it went before its turn");
        assert!(removals.in_turn("aside".to_owned(), work).await.unwrap());
        assert_eq!(project.names_in("worktrees"), ["2-deleted"]);
        assert_eq!(project.names_in("removed-worktrees").len(), 1);

        let work = removals.remove_in_place(&task, &in_place, REMOVAL_TIMEOUT, false);
        assert!(removals.in_turn("remove".to_owned(), work).await.unwrap());
        assert!(!Path::new(&in_place).exists());
        assert_eq!(project.names_in("removed-worktrees").len(), 1);
        assert!(!project.knows_worktree("1-moved") && !project.knows_worktree("2-deleted"));
    });
    assert!(project.reports.take().is_empty());
}

/// Nothing outside the project's worktrees is ever removed, and the failure of the work is what comes back.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_folder_that_is_no_worktree_is_refused() {
    let (project, task) = (Project::new(), a_task());
    let outside = project.at("tasks/one");
    std::fs::create_dir_all(&outside).unwrap();
    run(async {
        let removals = project.app.removals(&project.path).await.unwrap();
        for work in [
            removals.move_aside(&task, &outside, REMOVAL_TIMEOUT),
            removals.remove_in_place(&task, &outside, REMOVAL_TIMEOUT, true),
        ] {
            let refused = removals
                .in_turn("outside".to_owned(), work)
                .await
                .unwrap_err();
            let message = &refused.error().message;
            assert!(message.starts_with("Refusing to remove "), "{message}");
        }
        let failed = async { Err(Caught::named("TypeError", "the board is closed")) };
        let failed = removals.in_turn("fails".to_owned(), Box::pin(failed)).await;
        assert_eq!(
            failed.unwrap_err().error().name.as_deref(),
            Some("TypeError")
        );
        // One that is set up at this moment is left alone, which is no failure.
        let folder = project.at("worktrees/3-new");
        std::fs::create_dir_all(&folder).unwrap();
        let hold = project.app.worktrees.try_hold_worktree_creation(&folder);
        assert!(hold.is_some() && project.app.is_creation_in_flight(&folder));
        let work = removals.move_aside(&task, &folder, REMOVAL_TIMEOUT);
        assert!(!removals.in_turn("held".to_owned(), work).await.unwrap());
        drop(hold);
        assert!(!project.app.is_creation_in_flight(&folder));
    });
    assert_eq!(project.names_in("tasks"), ["one"]);
}

/// A project that is closed or deleted calls off the removals that still wait, and each says why.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_removal_that_waits_when_its_project_closes_is_not_done() {
    let project = Project::new();
    run(async {
        let removals = project.app.removals(&project.path).await.unwrap();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let first: BoxFuture<'static, _> = Box::pin(async move {
            held.await.unwrap();
            Ok(true)
        });
        let first = removals.in_turn("first".to_owned(), first);
        let second: BoxFuture<'static, _> = Box::pin(async { Ok(true) });
        let second = removals.in_turn("second".to_owned(), second);
        project.app.worktrees.clear_git_queue(&project.path);
        let refused = second.await.unwrap_err();
        assert_eq!(
            refused.error().message,
            "Git queue cleared (project closed)"
        );
        // What ran already goes on.
        release.send(()).unwrap();
        assert!(first.await.unwrap());
    });
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_says_whose_it_is() {
    let project = Project::new();
    let marked = project.add_worktree("1-marked", "task-1");
    let plain = project.at("worktrees/2-plain");
    std::fs::create_dir_all(&plain).unwrap();
    let app = &project.app;
    run(async {
        assert_eq!(
            app.read_task_mark(&marked).await.unwrap().as_deref(),
            Some("task-1")
        );
        assert_eq!(app.read_task_mark(&plain).await.unwrap(), None);
        assert!(app.is_marked_for_another_task(&marked, "task-2").await);
        assert!(!app.is_marked_for_another_task(&marked, "task-1").await);
        assert!(!app.is_marked_for_another_task(&plain, "task-2").await);
    });
    assert!(app.is_spare("spare_0123abcd") && !app.is_spare("1-marked"));
}

// runs-here: the only process is git, in a temp folder
#[test]
fn an_orphan_is_kept_for_two_weeks_or_deleted_at_once() {
    let (project, task) = (Project::new(), a_task());
    let app = &project.app;
    run(async {
        let ownership = project.ownership(&task).await;
        for (kind, name) in [
            (SetAsideKind::Worktrees, "worktrees"),
            (SetAsideKind::Tasks, "tasks"),
            (SetAsideKind::Artifacts, "artifacts"),
        ] {
            let orphan = project.at(&format!("{name}/orphan"));
            std::fs::create_dir_all(&orphan).unwrap();
            assert!(app.clear_links(&orphan).await);
            app.move_into_set_aside(&project.path, kind, &orphan).await;
            assert!(!Path::new(&orphan).exists());
            assert_eq!(project.names_in(&format!("set-aside/{name}")).len(), 1);
        }
        let now_ms = NOW_MS.cast_signed();
        app.purge_expired_set_aside(&ownership, now_ms + SET_ASIDE_RETENTION_MS - 1)
            .await;
        assert_eq!(project.names_in("set-aside/tasks").len(), 1);
        app.purge_expired_set_aside(&ownership, now_ms + SET_ASIDE_RETENTION_MS)
            .await;
        for name in ["worktrees", "tasks", "artifacts"] {
            assert!(project.names_in(&format!("set-aside/{name}")).is_empty());
        }

        let session = project.at("sessions/orphan");
        std::fs::create_dir_all(Path::new(&session).join("deep")).unwrap();
        app.remove_with_retry(&session).await.unwrap();
        assert!(!Path::new(&session).exists());
    });
}

// runs-here: the only process is git, in a temp folder
#[test]
fn git_answers_for_the_project_it_is_asked_about() {
    let project = Project::new();
    let worktree = project.add_worktree("1-kept", "task-1");
    let head = project.git(&["rev-parse", "main"]);
    let git: &dyn CleanupGit = &project.runs;
    run(async {
        let sha = git.local_branch_sha(&project.path, "main").await;
        assert_eq!(sha.as_deref(), Some(head.trim()));
        assert_eq!(git.local_branch_sha(&project.path, "gone").await, None);
        let listed = git.list_worktrees(&project.path).await.unwrap();
        assert!(
            listed
                .replace('/', std::path::MAIN_SEPARATOR_STR)
                .contains(&worktree),
            "{listed}"
        );
        git.run_here(&project.path, &["branch", "extra"])
            .await
            .unwrap();
        assert!(
            git.run_here(&project.path, &["branch", "-D", "gone"])
                .await
                .is_err()
        );
        // A folder of this computer, so its worktrees are looked for here.
        assert!(!git.runs_on_host(&project.path));
        // A recap reads through the same git.
        let answered = GitRuns::run(&project.runs, &project.path, &["rev-parse", "main"]).await;
        assert_eq!(answered.unwrap().trim(), head.trim());
        let failed = GitRuns::run(&project.runs, &project.path, &["rev-parse", "gone"]).await;
        assert!(failed.is_err());
    });
    assert_eq!(project.git(&["branch", "--list", "extra"]).trim(), "extra");
}

const UNCOMMITTED: &str = "uncommitted.ts";
const HAS_GIT_ENTRY: &str = "it has a .git, and Kangentic does not use that name";
const HOLDS_WORKTREE: &str = "it holds a git worktree Kangentic did not make";

impl Project {
    /// A worktree that somebody made with git alone, holding a file nobody committed.
    fn add_by_hand(&self, name: &str) -> String {
        let path = self.at(&format!("worktrees/{name}"));
        self.git(&["worktree", "add", "-q", "--detach", &path]);
        std::fs::write(Path::new(&path).join(UNCOMMITTED), "real work").unwrap();
        path
    }

    /// Sweeps the folders that no task names, two days from now. The lines it wrote to the log come back.
    fn sweep(&self, project_path: &str) -> Vec<String> {
        // What was just made would be too young to go.
        let in_two_days = SystemTime::now() + Duration::from_secs(2 * 24 * 60 * 60);
        let in_two_days = in_two_days.duration_since(UNIX_EPOCH).unwrap().as_millis();
        let thread = TestThread::starting_at(u64::try_from(in_two_days).unwrap());
        let made_up = World::with_rows(&[]).cleanup();
        let cleanup = ResourceCleanup {
            main: thread.main.clone(),
            rows: made_up.rows,
            disk: SessionDisk {
                files: Arc::new(SystemFiles),
                platform: Platform::current(),
            },
            worktrees: self.app.clone(),
            git: self.runs.clone(),
            sessions: made_up.sessions,
            app: made_up.app,
            leftovers: made_up.leftovers,
            uploads: made_up.uploads,
            workflows: made_up.workflows,
            reports: made_up.reports,
            memory: made_up.memory,
        };
        let written = Written::listen();
        run(cleanup.prune_orphaned_folders(project_path, &HashSet::new())).unwrap();
        written.take()
    }
}

fn assert_untouched(worktree: &str) {
    let file = Path::new(worktree).join(UNCOMMITTED);
    let text = std::fs::read_to_string(&file);
    assert_eq!(text.ok().as_deref(), Some("real work"), "{worktree}");
}

/// Other guards keep a folder too, so the log has to name this one.
fn assert_kept_because(lines: &[String], name: &str, reason: &str) {
    assert_written(
        lines,
        &format!("INFO [RESOURCE_CLEANUP] Kept worktree directory {name}: {reason}"),
    );
}

/// An agent's `git worktree add ../name` lies beside the worktrees of the tasks, and no row names it.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_that_somebody_made_by_hand_stays_with_its_work() {
    let project = Project::new();
    let worktree = project.add_by_hand("spike-login");
    let lines = project.sweep(&project.path);
    assert_untouched(&worktree);
    assert_kept_because(&lines, "spike-login", HAS_GIT_ENTRY);
    assert!(project.names_in("set-aside/worktrees").is_empty());
    let listed = project.git(&["worktree", "list", "--porcelain"]);
    assert!(listed.contains("/worktrees/spike-login"), "{listed}");
    // Git goes on listing a worktree that was moved away, and says so with this word.
    assert!(!listed.contains("prunable"), "{listed}");
}

/// `git worktree add ../fix/login` puts one into a folder that is no worktree itself.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_folder_with_a_worktree_inside_it_stays() {
    let project = Project::new();
    let nested = ["fix-ups/login", "it's für/log in"].map(|name| project.add_by_hand(name));
    // `fix` begins the name of one that holds a worktree, and holds none.
    for name in ["notes", "fix"] {
        std::fs::create_dir_all(project.at(&format!("worktrees/{name}"))).unwrap();
    }
    let lines = project.sweep(&project.path);
    for worktree in &nested {
        assert_untouched(worktree);
    }
    assert_kept_because(&lines, "fix-ups", HOLDS_WORKTREE);
    assert_kept_because(&lines, "it's für", HOLDS_WORKTREE);
    assert_eq!(project.names_in("worktrees").len(), 2);
    assert_eq!(project.names_in("set-aside/worktrees").len(), 2);
}

/// Git lists what a deleted task left too, so only the name tells it from somebody else's.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_leftover_with_a_name_of_ours_goes_though_git_lists_it() {
    let project = Project::new();
    for name in ["7", "7-1a2b3c4d", "fix-login-1a2b3c4d"] {
        project.add_by_hand(name);
    }
    project.sweep(&project.path);
    assert!(project.names_in("worktrees").is_empty());
    assert_eq!(project.names_in("set-aside/worktrees").len(), 3);
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_checkout_of_another_repository_stays() {
    let project = Project::new();
    let other = project.at("worktrees/other-repo");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(Path::new(&other).join(UNCOMMITTED), "real work").unwrap();
    project.git(&["-C", &other, "init", "-q"]);
    let lines = project.sweep(&project.path);
    assert_untouched(&other);
    assert_kept_because(&lines, "other-repo", HAS_GIT_ENTRY);
}

/// Git fails on the settings of the repository. What has a `.git` of its own needs no answer, and a folder
/// without one cannot be a worktree.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_stays_when_git_cannot_answer() {
    let project = Project::new();
    let worktree = project.add_by_hand("spike-login");
    std::fs::create_dir_all(project.at("worktrees/notes")).unwrap();
    let settings = Path::new(&project.path).join(".git/config");
    std::fs::write(settings, "[not a config").unwrap();
    let lines = project.sweep(&project.path);
    assert_untouched(&worktree);
    assert_kept_because(&lines, "spike-login", HAS_GIT_ENTRY);
    assert_eq!(project.names_in("worktrees"), ["spike-login"]);
}

/// Git lists the real path, and the project has the one of the link.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_stays_when_the_project_is_opened_through_a_link() {
    let project = Project::new();
    let worktree = project.add_by_hand("fix/login");
    let elsewhere = tempfile::tempdir().unwrap();
    let link = elsewhere.path().join("linked-project");
    let link = link.to_str().unwrap();
    let disk: &dyn WorktreeDisk = &SystemFiles;
    disk.make_link(&project.path, link, LinkKind::Junction)
        .unwrap();
    let lines = project.sweep(link);
    disk.unlink(link).unwrap();
    assert_untouched(&worktree);
    assert_kept_because(&lines, "fix", HOLDS_WORKTREE);
}

/// Git lists the worktree where it was before.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_stays_after_its_project_moved() {
    let project = Project::new();
    project.add_by_hand("fix/login");
    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("moved");
    std::fs::rename(&project.path, &moved).unwrap();
    let moved = moved.to_str().unwrap();
    let lines = project.sweep(moved);
    let platform = Platform::current();
    assert_untouched(&platform.join(&[moved, ".kangentic", "worktrees", "fix", "login"]));
    assert_kept_because(&lines, "fix", HOLDS_WORKTREE);
}
