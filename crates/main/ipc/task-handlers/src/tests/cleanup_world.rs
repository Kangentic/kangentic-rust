//! The app's own clean-up of a task over a made-up app that writes down what it is asked. No terminal and no
//! process is real. Other crates' tests take this file in by its path.

#![allow(dead_code, reason = "each crate that takes this in uses a part of it")]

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
use kangentic_automations::AbortSignal;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, LocalAttachmentFiles, SoftAccess};
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::spawn_with_abort::ShellLaunch;
use kangentic_git_core::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::disk::{DiskError, WorktreeDisk};
use kangentic_git_worktrees::local_only_commits::PullRequests;
use kangentic_git_worktrees::work_state::{CreatePullRequestAvailability, PullRequestHeadLocation};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};
use kangentic_ipc_helpers::app::{
    Agents, AppState, Failure, FixedTags, MainWindow, OpenProject, Reports, ServiceAgent,
    SessionPathContext, Sessions, TaskLock, TaskLocks,
};
use kangentic_ipc_helpers::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET,
};
use kangentic_ipc_helpers::project_repos::ProjectRepos;
use kangentic_ipc_helpers::task_cleanup::outside::{
    ChurnReads, DesignAgentEnds, DraftRemoval, ReapRequest, TaskSessions, TerminalStops,
};
use kangentic_ipc_helpers::task_cleanup::{AccountStops, DoneRemovalRetries, TaskCleanup};
use kangentic_ipc_helpers::task_delete::{AskedTaskIds, TaskArtifacts, TaskDeletion, WorkflowNews};
use kangentic_ipc_helpers::task_windows::{PopOutWindows, TaskBrowsers, TaskWindows};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    AppConfig, AutoCommandResultNotice, ConversationExpiredNotice, LeftoverProcessReport, PRState,
    Project, Session, SpawnWarningKind, StoredCliTarget, Task,
};
use kangentic_transition_engine::cleanup_outside::SessionEnds;
use kangentic_transition_engine::session_disk::SessionDisk;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent_app::{Background, Settings};
use kangentic_workflows::app::{Database, Databases, Projects};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::task::{JoinHandle, LocalSet};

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
        repository.git(&["config", "user.email", "dev@example.com"]);
        repository.git(&["config", "user.name", "Dev"]);
        repository.git(&["config", "commit.gpgsign", "false"]);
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
    asked: RefCell<Vec<String>>,
    session_is_dead: Cell<bool>,
    /// The deleted task's worktree.
    folder: RefCell<String>,
}

impl Far {
    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }

    fn is_folder_there(&self) -> bool {
        Path::new(&*self.folder.borrow()).exists()
    }
}

impl SessionEnds for Far {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        self.note(format!("kill {session_id}"));
        if self.session_is_dead.get() {
            return Err(Caught::named("Error", "no such session"));
        }
        Ok(())
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.note(format!("await exit {session_id}"));
        Box::pin(async { Ok(()) })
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
        Box::pin(async {})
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
        Box::pin(async { Ok(Vec::new()) })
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
        None
    }

    fn path(&self) -> Option<String> {
        None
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

impl kangentic_ipc_helpers::app::Reports for FarReports {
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

fn joined_cleanup(repository: &Repository, far: &Rc<Far>, rest: &Rc<Rest>) -> TaskCleanup {
    let platform = Platform::current();
    let reports: Rc<dyn Reports> = Rc::new(FarReports);
    let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
    let trees = Rc::new(repository.worktrees.clone());
    TaskCleanup {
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
    }
}

/// The clean-up as the app joins it, and what it was asked.
pub struct Cleanup {
    pub cleanup: TaskCleanup,
    far: Rc<Far>,
    _repository: Repository,
}

impl Cleanup {
    /// To be called inside a `LocalSet`.
    pub fn new() -> Self {
        let repository = Repository::new();
        let (far, rest) = (Rc::new(Far::default()), Rc::new(Rest::default()));
        let cleanup = joined_cleanup(&repository, &far, &rest);
        Self {
            cleanup,
            far,
            _repository: repository,
        }
    }

    pub fn take_asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.far.asked.borrow_mut())
    }

    /// From now on a terminal that is to end is not there.
    pub fn session_is_dead(&self) {
        self.far.session_is_dead.set(true);
    }

    /// A deletion whose other parts do nothing.
    pub fn deletion(&self) -> TaskDeletion {
        TaskDeletion {
            cleanup: self.cleanup.clone(),
            artifacts: Rc::new(Idle),
            asked: Rc::new(Idle),
            workflows: Rc::new(Idle),
            global: Rc::new(kangentic_database::global_in_memory(&SystemStamps).unwrap()),
            dev_ports: Arc::default(),
            home_links: Arc::default(),
        }
    }
}

struct Idle;

impl TaskArtifacts for Idle {
    fn remove(&self, _: Option<&str>, _: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(async {})
    }
}

impl AskedTaskIds for Idle {
    fn read(&self) -> Vec<String> {
        Vec::new()
    }

    fn save(&self, _: Vec<String>) {}
}

impl WorkflowNews for Idle {
    fn wake(&self) {}

    fn task_changed(&self, _: Option<&Task>, _: Option<&str>) {}
}

/// Git needs the real clock.
pub fn run<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    LocalSet::new().block_on(&runtime, work)
}

fn filled<Row: DeserializeOwned>(mut row: Value, given: &Value) -> Row {
    let members = given.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(members);
    serde_json::from_value(row).unwrap()
}

pub fn task(given: &Value) -> Task {
    // Two halves, because one macro does not take this many members.
    let mut row = json!({
        "id": "t0", "display_id": 1, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "c1", "position": 0, "agent": null, "session_id": null, "worktree_path": null,
        "worktree_folder": null, "worktree_skip_reason": null, "branch_name": null, "pr_number": null,
        "pr_url": null, "pr_state": null, "pr_merge_readiness": null, "pr_head_sha": null,
        "pr_head_branch": null, "pr_head_repository": null, "pr_maintainer_can_push": null,
        "pr_head_local_sha": null, "head_sha": null, "pushed_branch": null, "external_id": null,
        "external_source": null, "external_url": null, "base_branch": null, "resolved_base_branch": null,
        "use_worktree": null, "labels": [], "priority": 0, "model_override": null, "effort_override": null,
        "agent_override": null, "permission_mode": null, "auto_command": null, "profile_id": null,
    });
    let rest = json!({
        "run_mode": "column_settings", "automations_disabled": false, "workflow_id": null,
        "workflow_project_id": null, "route_start_swimlane_id": null, "route_last_swimlane_id": null,
        "skipped_swimlane_ids": [], "wait_swimlane_ids": [], "canvas_x": null, "canvas_y": null,
        "plan_approval": null, "attachment_count": 0, "auto_command_state": null, "auto_command_text": null,
        "auto_command_error": null, "auto_command_at": null, "detail_view_state": null, "archived_at": null,
        "created_at": "2026-01-01T00:00:00.000Z", "updated_at": "2026-01-01T00:00:00.000Z",
    });
    let rest = rest.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(rest);
    filled(row, given)
}
