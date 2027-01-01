//! The app's own clean-up of a task over a made-up app that writes down what it is asked. No terminal and no
//! process is real. Other crates' tests take this file in by its path.

#![allow(dead_code, reason = "each crate that takes this in uses a part of it")]

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::AbortSignal;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{FailureLog, LocalAttachmentFiles, SoftAccess};
use kangentic_git_core::worktree::worktree_head::WorktreeHead;
use kangentic_git_worktrees::git::remote_worktree::{RemoteWorktreeOwnership, WorktreeOwner};
use kangentic_git_worktrees::removal::worktree_removal::WorktreeRemovalProfile;
use kangentic_ipc_task_lifecycle::app::{
    Agents, AppState, Failure, FixedTags, MainWindow, OpenProject, Reports, ServiceAgent,
    SessionPathContext, Sessions, TaskLock, TaskLocks,
};
use kangentic_ipc_task_lifecycle::cleanup::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET,
};
use kangentic_ipc_task_lifecycle::cleanup::session_folders::FolderRemoval;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{
    ChurnReads, DesignAgentEnds, DraftRemoval, ReapRequest, RemovableWorktrees, TaskSessions,
    TerminalStops, WorktreeRemover,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{
    AccountStops, DoneRemovalRetries, TaskCleanup,
};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::{
    AskedTaskIds, TaskArtifacts, TaskDeletion, WorkflowNews,
};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_windows::{PopOutWindows, TaskBrowsers, TaskWindows};
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{Held, Work};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    AppConfig, AutoCommandResultNotice, ConversationExpiredNotice, LeftoverProcessReport, Project,
    Session, SpawnWarningKind, StoredCliTarget, Task,
};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use kangentic_workflows::app::{Database, Databases, Projects};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::task::{LocalSet, yield_now};

/// The whole app around the clean-up. It has no worktree and no folder, so nothing here asks for one.
#[derive(Default)]
struct Far {
    asked: Rc<RefCell<Vec<String>>>,
    session_is_dead: Cell<bool>,
}

impl Far {
    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }

    /// Ends only after others had their turn, and is written down then. So a clean-up that does not wait for it
    /// has its next step in the list first.
    fn note_later(&self, what: String) -> LocalBoxFuture<'static, ()> {
        let asked = self.asked.clone();
        Box::pin(async move {
            yield_now().await;
            yield_now().await;
            asked.borrow_mut().push(what);
        })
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
        let exited = self.note_later(format!("exited {session_id}"));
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
        self.note_later(format!("the terminals of {task_id} are gone"))
    }

    fn reap_task_processes(
        &self,
        request: ReapRequest,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        for task in &request.tasks {
            self.note(format!(
                "reap {} {} in {:?} of {:?}",
                request.caller.as_str(),
                task.id,
                task.worktree_path,
                request.project_path,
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

/// The app knows no project here.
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

/// A project's database that has none of the tasks, as when a task was deleted meanwhile.
fn empty_database() -> Database {
    let connection = kangentic_database::project_in_memory(&SystemStamps).unwrap();
    Database::new(Rc::new(connection), || Ok(empty_database()))
}

impl Databases for Far {
    fn get(&self, _: &str) -> Result<Database, WorkflowError> {
        unreachable!()
    }

    fn existing(&self, _: &str) -> Result<Option<Database>, WorkflowError> {
        unreachable!()
    }

    fn open(&self, _: &str) -> Option<Database> {
        Some(empty_database())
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

impl RemovableWorktrees for Far {
    fn is_on_host(&self, _: &str) -> bool {
        unreachable!()
    }

    fn ownership<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: &'a WorktreeOwner,
    ) -> Work<'a, Option<RemoteWorktreeOwnership>> {
        unreachable!()
    }

    fn head<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, WorktreeHead> {
        unreachable!()
    }

    fn wait_for_creation<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn prepare<'a>(&'a self, _: &'a str, _: WorktreeRemovalProfile) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn remover<'a>(&'a self, _: &'a str) -> Work<'a, Rc<dyn WorktreeRemover>> {
        unreachable!()
    }

    fn lock_in_background(&self, _: &str, _: String) -> Work<'static, Held> {
        unreachable!()
    }

    fn schedule_deletion(&self, _: &str) {
        unreachable!()
    }
}

impl FolderRemoval for Far {
    fn remove(&self, _: String) -> LocalBoxFuture<'_, Result<(), Failure>> {
        unreachable!()
    }
}

impl Background for Far {
    fn spawn(&self, _: LocalBoxFuture<'static, ()>) {
        unreachable!()
    }
}

fn joined_cleanup(far: &Rc<Far>) -> TaskCleanup {
    let platform = Platform::current();
    let reports: Rc<dyn Reports> = Rc::new(FarReports);
    let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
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
        worktrees: far.clone(),
        folders: far.clone(),
        locks: far.clone(),
        churn: far.clone(),
        timers,
        background: far.clone(),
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
}

impl Cleanup {
    pub fn new() -> Self {
        let far = Rc::new(Far::default());
        let cleanup = joined_cleanup(&far);
        Self { cleanup, far }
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

/// A thread of its own, as the app has for all this.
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
