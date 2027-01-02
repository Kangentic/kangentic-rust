//! What an agent's delete of a task takes from the disk, with the app's own clean-up and worktrees on a real
//! repository. Terminals, processes and windows are made up, and write down what they are asked.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::error::Error;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_agent_core::project_context::{AppTaskEnds, ProjectContext, TaskEnds as _};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_automations::AbortSignal;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, LocalAttachmentFiles, SoftAccess};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_git_worktrees::git::local_only_commits::PullRequests;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::state::work_state::{
    CreatePullRequestAvailability, PullRequestHeadLocation,
};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};
use kangentic_ipc_task_lifecycle::app::{
    Agents, AppState, Failure, FixedTags, MainWindow, OpenProject, Reports, ServiceAgent,
    SessionPathContext, Sessions, TaskLock, TaskLocks,
};
use kangentic_ipc_task_lifecycle::cleanup::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{
    ChurnReads, DesignAgentEnds, DraftRemoval, ReapRequest, TaskSessions, TerminalStops,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{
    AccountStops, DoneRemovalRetries, TaskCleanup,
};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_windows::{PopOutWindows, TaskBrowsers, TaskWindows};
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{LockRequest, TaskWorktrees};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    AppConfig, AutoCommandResultNotice, ConversationExpiredNotice, LeftoverProcessOutcome,
    LeftoverProcessPlace, LeftoverProcessReport, PRState, Project, Session, SpawnWarningKind,
    StoredCliTarget, Task,
};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use kangentic_workflows::app::{Database, Databases, Projects};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use tokio::task::{JoinHandle, LocalSet};

use super::bench::Log;
use super::rows::task;
use super::world::World;

const TASK: &str = "aaaaaaaa-gone";

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_766_480_887_654
    }
}

/// What git and the worktrees would have reported.
#[derive(Default)]
struct Reported(Mutex<Vec<String>>);

impl Telemetry for Reported {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}

    fn report_handled_error(&self, _: HandledError) {
        self.0.lock().unwrap().push("a handled error".to_owned());
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Reported {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        self.0.lock().unwrap().push(error.to_string());
        false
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
        unreachable!("a removal asks for no pull request")
    }

    fn is_foreign_to<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, bool> {
        unreachable!("a removal asks for no pull request")
    }

    fn create_availability<'a>(
        &'a self,
        _: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability> {
        unreachable!("a removal asks for no pull request")
    }

    fn head_location<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        unreachable!("a removal asks for no pull request")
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

fn joined(parts: &[&str]) -> String {
    Platform::current().join(parts)
}

/// A project with a repository, and a neighbour of the task that is deleted: its worktree with work that is not
/// committed, its branch and its session folder.
struct Repository {
    folder: tempfile::TempDir,
    path: String,
    worktrees: Worktrees,
    reported: Arc<Reported>,
}

impl Repository {
    fn new() -> Self {
        let platform = Platform::current();
        let folder = tempfile::tempdir().unwrap();
        let path = SystemFiles
            .real_path(folder.path().to_str().unwrap())
            .unwrap();
        let files = Arc::new(SystemFiles);
        let reported = Arc::new(Reported::default());
        let telemetry = reported.clone();
        let policy =
            move |options| UtilityRestartPolicy::new(options, telemetry.clone(), Arc::default());
        let git = Git::new(GitParts {
            off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
            files: files.clone(),
            platform,
            environment: Arc::new(process_environment),
            current_directory: Arc::new(|| None),
            look_up: look_up_on_path(files, Arc::new(process_environment), platform),
            clock: Arc::new(FixedClock),
            reports: reported.clone(),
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
            telemetry: reported.clone(),
            copy_client: Arc::new(WorktreeCopyClient::new(
                Arc::new(|| Err(PlainError::new("no worker"))),
                policy(worktree_copy_policy_options()),
                disk,
                platform,
            )),
            worktree_folders_of: |_| HashSet::new(),
        });
        let repository = Self {
            folder,
            path,
            worktrees,
            reported,
        };
        repository.git(&["init", "-q", "-b", "main"]);
        // A folder that is not there, so that no hook of this computer's own settings runs.
        repository.git(&["config", "core.hooksPath", "no-hooks"]);
        repository.git(&["config", "user.email", "dev@example.com"]);
        repository.git(&["config", "user.name", "Dev"]);
        repository.git(&["config", "commit.gpgsign", "false"]);
        // A newer git prunes worktrees behind a commit, and takes one that is only half made.
        repository.git(&["config", "maintenance.auto", "false"]);
        repository.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        repository.worktree(&repository.worktree_path("stays"), "task/stays");
        std::fs::write(repository.neighbours_work(), "not committed").unwrap();
        repository.session_folder("s-other");
        repository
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

    fn worktree_path(&self, name: &str) -> String {
        joined(&[&self.path, ".kangentic", "worktrees", name])
    }

    fn worktree(&self, path: &str, branch: &str) {
        self.git(&["worktree", "add", "-q", "-b", branch, path]);
        std::fs::write(Path::new(path).join("work.txt"), "not committed").unwrap();
    }

    fn session_folder(&self, session_id: &str) -> String {
        let folder = joined(&[&self.path, ".kangentic", "sessions", session_id]);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(Path::new(&folder).join("status.json"), "{}").unwrap();
        folder
    }

    fn has_branch(&self, branch: &str) -> bool {
        !self.git(&["branch", "--list", branch]).trim().is_empty()
    }

    fn neighbours_work(&self) -> String {
        joined(&[&self.worktree_path("stays"), "work.txt"])
    }

    fn assert_the_neighbour_has_everything(&self) {
        let work = std::fs::read_to_string(self.neighbours_work()).unwrap();
        assert_eq!(work, "not committed");
        assert!(self.has_branch("task/stays"));
        let listed = self.git(&["worktree", "list", "--porcelain"]);
        assert!(listed.contains("task/stays"), "{listed}");
        let session = joined(&[&self.path, ".kangentic", "sessions", "s-other"]);
        assert!(Path::new(&session).join("status.json").exists());
    }
}

/// Everything beyond the disk and git.
#[derive(Default)]
struct Far {
    asked: Rc<RefCell<Vec<String>>>,
    /// A program of the task still runs in its worktree after the reap.
    is_left_running: Cell<bool>,
    /// The deleted task's worktree.
    folder: RefCell<String>,
}

impl Far {
    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }

    /// Ends only when it is polled again, and notes its end. So work that nobody waits for never notes one.
    fn ends_later(&self, what: String) -> LocalBoxFuture<'static, ()> {
        let asked = self.asked.clone();
        Box::pin(async move {
            tokio::task::yield_now().await;
            asked.borrow_mut().push(what);
        })
    }

    fn is_folder_there(&self) -> bool {
        Path::new(&*self.folder.borrow()).exists()
    }
}

impl SessionEnds for Far {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        self.note(format!("kill {session_id}"));
        Ok(())
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.note(format!("await exit {session_id}"));
        let exited = self.ends_later(format!("exited {session_id}"));
        Box::pin(async {
            exited.await;
            Ok(())
        })
    }

    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        self.note(format!("remove {session_id}"));
        Ok(())
    }
}

impl Sessions for Far {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        unreachable!()
    }

    fn home_account_id(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn path_context(&self, _: &str) -> Option<SessionPathContext> {
        unreachable!()
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        unreachable!()
    }

    fn end_command_terminal(&self, _: &str) {
        unreachable!()
    }

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl TaskSessions for Far {
    fn remove_by_task_id(
        &self,
        task_id: &str,
        keep_shell_panes: bool,
    ) -> LocalBoxFuture<'static, ()> {
        self.note(format!(
            "remove by task {task_id}, shell panes kept: {keep_shell_panes}"
        ));
        self.ends_later(format!("removed by task {task_id}"))
    }

    fn reap_task_processes(
        &self,
        request: ReapRequest,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        for task in &request.tasks {
            self.note(format!(
                "reap {} {} in {:?} of {:?}, folder there: {}",
                request.caller.as_str(),
                task.id,
                task.worktree_path,
                request.project_path,
                self.is_folder_there()
            ));
        }
        let is_left = self.is_left_running.get();
        let tasks = request.tasks.into_iter().filter(|_| is_left);
        let left = tasks.map(|task| LeftoverEntry {
            task_id: task.id,
            pid: 4321,
            start_key: "1".to_owned(),
            label: "node (vite)".to_owned(),
            outcome: LeftoverProcessOutcome::Failed,
            reason: None,
            because: None,
            place: LeftoverProcessPlace::Worktree,
        });
        let left: Vec<LeftoverEntry> = left.collect();
        Box::pin(async { Ok(left) })
    }

    fn check_reported_processes(
        &self,
        _: Vec<ProcessIdentity>,
    ) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        unreachable!()
    }
}

impl TerminalStops for Far {
    fn stop_before_reap<'a>(
        &'a self,
        _: Option<&'a str>,
        tasks: &'a [TerminalStopTask],
        _: Option<&'a AbortSignal>,
    ) -> LocalBoxFuture<'a, ()> {
        for task in tasks {
            self.note(format!("stop script {}", task.id));
        }
        Box::pin(async {})
    }
}

impl DesignAgentEnds for Far {
    fn end_for(
        &self,
        project_id: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.note(format!("end design agent {project_id:?} {task_id}"));
        Box::pin(async { Ok(()) })
    }
}

impl PopOutWindows for Far {
    fn close_for_task(&self, project_id: &str, task_id: &str) -> Result<usize, Failure> {
        self.note(format!("close windows {project_id} {task_id}"));
        Ok(0)
    }

    fn open_keys(&self) -> Vec<String> {
        unreachable!()
    }

    fn has_browser(&self, _: &str, _: &str) -> bool {
        unreachable!()
    }

    fn close_browser(&self, _: &str, _: &str) -> Result<(), Failure> {
        unreachable!()
    }
}

impl TaskBrowsers for Far {
    fn forget_agent_control(&self, _: Option<&str>, _: &str) {}

    fn destroy_lanes(&self, task_id: &str) -> usize {
        self.note(format!("close hidden browsers {task_id}"));
        0
    }

    fn forget_design_browser(&self, _: &str) -> usize {
        0
    }
}

impl ChurnReads for Far {
    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        self.note(format!("wait for the count in {folder}"));
        Box::pin(async {})
    }
}

impl Settings for Far {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        Rc::new(AppConfig::default())
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(AppConfig::default())
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

/// The app knows no project here, so no project's database is asked.
impl Projects for Far {
    fn list(&self) -> Result<Vec<Project>, WorkflowError> {
        Ok(Vec::new())
    }

    fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        unreachable!()
    }

    fn get(&self, _: &str) -> Result<Option<Project>, WorkflowError> {
        unreachable!()
    }

    fn is_hidden(&self, _: &str) -> Result<bool, WorkflowError> {
        unreachable!()
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        unreachable!()
    }

    fn context_path(&self, _: &str) -> Result<Option<String>, WorkflowError> {
        unreachable!()
    }
}

impl Databases for Far {
    fn get(&self, _: &str) -> Result<Database, WorkflowError> {
        unreachable!()
    }

    fn existing(&self, _: &str) -> Result<Option<Database>, WorkflowError> {
        unreachable!()
    }

    fn open(&self, _: &str) -> Option<Database> {
        unreachable!()
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

impl OpenProject for Far {
    fn id(&self) -> Option<String> {
        unreachable!()
    }

    fn path(&self) -> Option<String> {
        unreachable!()
    }

    fn close(&self) {
        unreachable!()
    }
}

impl FailureLog for Far {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {
        unreachable!()
    }

    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {
        unreachable!()
    }
}

impl Agents for Far {
    fn get(&self, _: &str) -> Option<Rc<dyn ServiceAgent>> {
        unreachable!()
    }

    fn names(&self) -> Vec<String> {
        unreachable!()
    }
}

impl DraftRemoval for Far {
    fn discard(&self, _: &str, _: &str, _: bool) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl TaskLocks for Far {
    fn lock(&self, _: &str) -> LocalBoxFuture<'static, TaskLock> {
        unreachable!()
    }
}

impl kangentic_ipc_task_lifecycle::app::Reports for FarReports {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{source}: {error}")
    }
}

struct FarReports;

impl AppState for Far {
    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl MainWindow for Far {
    fn is_destroyed(&self) -> bool {
        unreachable!()
    }

    fn page_id(&self) -> u32 {
        unreachable!()
    }

    fn project_list_changed(&self) {
        unreachable!()
    }

    fn task_changed_in_other_window(&self, _: &str) -> Result<(), Failure> {
        unreachable!()
    }

    fn leftover_processes(&self, _: &LeftoverProcessReport) -> Result<(), Failure> {
        unreachable!()
    }

    fn auto_command_result(&self, _: &AutoCommandResultNotice) -> Result<(), Failure> {
        unreachable!()
    }

    fn spawn_blocked(&self, _: &str, _: &str, _: &str, _: Option<&str>) {
        unreachable!()
    }

    fn spawn_warning(&self, _: &str, _: &str, _: Option<&str>, _: SpawnWarningKind) {
        unreachable!()
    }

    fn conversation_expired(&self, _: &ConversationExpiredNotice) {
        unreachable!()
    }

    fn close_browser_panes(&self, _: &str, _: &[String]) -> Result<(), Failure> {
        unreachable!()
    }
}

/// Keeps the work that goes on after a call has answered, so a test can wait for its end.
#[derive(Default)]
struct Rest(RefCell<Vec<JoinHandle<()>>>);

impl Background for Rest {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.borrow_mut().push(tokio::task::spawn_local(work));
    }
}

/// The app's own clean-up of a deleted task.
fn task_ends(repository: &Repository, far: &Rc<Far>, rest: &Rc<Rest>) -> AppTaskEnds {
    let platform = Platform::current();
    let reports: Rc<dyn Reports> = Rc::new(FarReports);
    let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
    let trees = Rc::new(repository.worktrees.clone());
    let cleanup = TaskCleanup {
        repos: ProjectRepos {
            open: far.clone(),
            projects: far.clone(),
            databases: far.clone(),
            stamps: Rc::new(SystemStamps),
            failure_log: far.clone(),
            attachment_files: Rc::new(LocalAttachmentFiles),
        },
        settings: far.clone(),
        agents: far.clone(),
        accounts: Rc::new(AccountStops(Arc::default())),
        disk: SessionDisk {
            files: Arc::new(SystemFiles),
            platform,
        },
        stop_scripts: far.clone(),
        previews: None,
        sessions: far.clone(),
        design_agents: far.clone(),
        drafts: far.clone(),
        windows: TaskWindows {
            pop_outs: far.clone(),
            browsers: far.clone(),
            reports: reports.clone(),
        },
        main_window: far.clone(),
        leftovers: LeftoverProcessReports::new(
            timers.clone(),
            Rc::new(SystemStamps),
            reports.clone(),
            REPORT_QUIET,
            REPORT_MAX_WAIT,
        ),
        worktrees: trees.clone(),
        folders: trees,
        locks: far.clone(),
        churn: far.clone(),
        timers,
        background: rest.clone(),
        platform,
        reports,
        app: far.clone(),
        retries: Rc::new(DoneRemovalRetries::default()),
    };
    AppTaskEnds {
        cleanup: Rc::new(cleanup),
        worktrees: repository.worktrees.clone(),
    }
}

/// The project's tools over the app's own clean-up, as the app joins them.
fn tools(repository: &Repository, far: &Rc<Far>, rest: &Rc<Rest>) -> ProjectContext {
    let scene = json!({
        "project": { "path": repository.path },
        "settings": { "git": { "autoCleanup": true } },
    });
    let mut app = World::new(&scene, Log::default()).app();
    app.platform = Platform::current();
    app.background = rest.clone();
    app.task_ends = Rc::new(task_ends(repository, far, rest));
    ProjectContext::of(app, "p1").unwrap().unwrap()
}

fn deleted_task(worktree_path: &str) -> Task {
    task(&json!({
        "id": TASK, "title": "Gone", "session_id": "s-now",
        "worktree_path": worktree_path, "branch_name": "task/gone",
    }))
}

/// Deletes the task, and answers the work that follows.
fn delete(context: &ProjectContext, rest: &Rest, worktree_path: &str) -> JoinHandle<()> {
    let sessions = ["s-old".to_owned(), "s-now".to_owned()];
    context.task_deleted(&deleted_task(worktree_path), &sessions);
    rest.0.borrow_mut().pop().unwrap()
}

/// A limit for a test that hangs.
async fn finished(work: JoinHandle<()>) {
    let ended = tokio::time::timeout(Duration::from_secs(30), work).await;
    ended.expect("the clean-up hangs").unwrap();
}

/// Git needs the real clock.
fn run<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    LocalSet::new().block_on(&runtime, work)
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_deleted_task_loses_its_terminal_worktree_branch_and_session_folders_and_no_other_does() {
    let repository = Repository::new();
    let gone = repository.worktree_path("gone");
    repository.worktree(&gone, "task/gone");
    let folders = ["s-old", "s-now"].map(|id| repository.session_folder(id));
    let (far, rest) = (Rc::new(Far::default()), Rc::new(Rest::default()));
    far.folder.replace(gone.clone());
    run(async {
        let context = tools(&repository, &far, &rest);
        let worktrees: &dyn TaskWorktrees = &repository.worktrees;
        let request = LockRequest {
            priority: GitQueuePriority::User,
            label: "somebody else".to_owned(),
            on_wait_progress: None,
        };
        let held = worktrees.lock(&repository.path, request).await.unwrap();
        let mut work = delete(&context, &rest, &gone);
        // The last thing it asks before it wants its turn at git.
        let last = format!("wait for the count in {gone}");
        let reached = async {
            while far.asked.borrow().last() != Some(&last) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let reached = tokio::time::timeout(Duration::from_secs(30), reached).await;
        reached.expect("the clean-up hangs");
        // A removal that does not wait is noticed when it ends within this time. On a slow computer it may take
        // longer and pass, but one that waits never fails here.
        let early = tokio::time::timeout(Duration::from_millis(500), &mut work).await;
        assert!(early.is_err(), "it did not wait for its turn at git");
        assert!(Path::new(&gone).exists());
        drop(held);
        finished(work).await;
    });
    assert!(!Path::new(&gone).exists());
    assert!(!repository.has_branch("task/gone"));
    for folder in folders {
        assert!(!Path::new(&folder).exists(), "{folder}");
    }
    repository.assert_the_neighbour_has_everything();
    let path = &repository.path;
    assert_eq!(
        *far.asked.borrow(),
        [
            "kill s-now".to_owned(),
            "await exit s-now".to_owned(),
            "remove s-now".to_owned(),
            format!("remove by task {TASK}, shell panes kept: false"),
            "exited s-now".to_owned(),
            format!("removed by task {TASK}"),
            format!("end design agent Some(\"p1\") {TASK}"),
            format!("close windows p1 {TASK}"),
            format!("close hidden browsers {TASK}"),
            format!("stop script {TASK}"),
            format!(
                "reap mcp_delete {TASK} in {:?} of {:?}, folder there: true",
                Some(&gone),
                Some(path)
            ),
            format!("wait for the count in {gone}"),
        ]
    );
    assert_eq!(*repository.reported.0.lock().unwrap(), Vec::<String>::new());
}

/// Git refuses to delete a branch while it still has a note of a worktree on it, so the note has to go first.
/// Nothing says that a terminal is dead already, so it is ended and waited for like any other.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_dead_terminal_and_a_folder_removed_by_hand_do_not_keep_the_branch_of_a_deleted_task() {
    let repository = Repository::new();
    let gone = repository.worktree_path("gone");
    repository.worktree(&gone, "task/gone");
    std::fs::remove_dir_all(&gone).unwrap();
    let (far, rest) = (Rc::new(Far::default()), Rc::new(Rest::default()));
    run(async {
        let context = tools(&repository, &far, &rest);
        finished(delete(&context, &rest, &gone)).await;
    });
    assert!(!repository.has_branch("task/gone"));
    repository.assert_the_neighbour_has_everything();
    let asked = far.asked.borrow();
    assert_eq!(
        asked[..6],
        [
            "kill s-now".to_owned(),
            "await exit s-now".to_owned(),
            "remove s-now".to_owned(),
            format!("remove by task {TASK}, shell panes kept: false"),
            "exited s-now".to_owned(),
            format!("removed by task {TASK}"),
        ]
    );
}

/// The removal of the folder has to know it: a folder that such a program holds open may not go.
// runs-here: the only process is git, in a temp folder
#[test]
fn the_clean_up_of_a_deleted_task_says_whether_a_program_still_runs_in_its_worktree() {
    let repository = Repository::new();
    let (far, rest) = (Rc::new(Far::default()), Rc::new(Rest::default()));
    let ends = task_ends(&repository, &far, &rest);
    let ended = TerminalStopTask {
        id: TASK.to_owned(),
        worktree_path: Some(repository.worktree_path("gone")),
        title: Some("Gone".to_owned()),
    };
    run(async {
        assert!(!ends.reap(&repository.path, &ended).await.unwrap());
        far.is_left_running.set(true);
        assert!(ends.reap(&repository.path, &ended).await.unwrap());
    });
}

/// A row can name a folder that is not one of the project's own worktrees.
// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_outside_the_projects_own_folder_is_kept_with_its_branch_when_a_task_is_deleted() {
    let repository = Repository::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = joined(&[
        &SystemFiles
            .real_path(elsewhere.path().to_str().unwrap())
            .unwrap(),
        "tree",
    ]);
    repository.worktree(&outside, "task/gone");
    let (far, rest) = (Rc::new(Far::default()), Rc::new(Rest::default()));
    let errors = Log::default();
    kangentic_port_fixtures::keep_every_line();
    let _logging = tracing::subscriber::set_default(errors.clone());
    run(async {
        let context = tools(&repository, &far, &rest);
        finished(delete(&context, &rest, &outside)).await;
    });
    let work = std::fs::read_to_string(Path::new(&outside).join("work.txt")).unwrap();
    assert_eq!(work, "not committed");
    assert!(repository.has_branch("task/gone"));
    repository.assert_the_neighbour_has_everything();
    let lines = errors.take();
    let failures: Vec<&str> = lines
        .iter()
        .filter(|line| line[0] == "error")
        .filter_map(|line| line[1].as_str())
        .collect();
    assert_eq!(failures.len(), 1, "{lines:?}");
    assert!(
        failures[0]
            .starts_with("[mcp-http delete] Cleanup failed for task aaaaaaaa: Refusing to remove "),
        "{failures:?}"
    );
    assert!(failures[0].contains("it is not a direct child of"));
}
