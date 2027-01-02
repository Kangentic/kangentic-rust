//! An app with real stores and no main process behind them. The tests and the example pages both use it.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::{pending, poll_fn, ready};
use std::rc::Rc;
use std::task::Poll;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use jiff::tz::TimeZone;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_dialogs::app::{
    DialogPieces, DialogsApp, DialogsParts, Elsewhere, Pieces, SelectField, TaskBoardFacts,
    use_dialogs_app_provider,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::git::use_base_ref_kind::{BaseRefWindow, BaseRefs};
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::projects::use_add_project::{AddProject, AddProjectWindow};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_leftover_recheck::LeftoverRecheckPage;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, GIT_BRANCH, GIT_COMMIT_HORIZONTAL, MILESTONE};
use kangentic_ui_pop_out::app::ChangesPanel;
use kangentic_ui_stores::config::{ConfigState, ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::leftover_processes::{LeftoverProcesses, LeftoverProcessesWindow};
use kangentic_ui_stores::projects::{ProjectWindow, Projects, ProjectsState};
use kangentic_ui_stores::ssh::{SshHosts, SshState, SshWindow};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores::{Board, Shared, Store, Subscription};
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_utils_board::git_branches::{BranchSource, BranchesAnswer, GitBranches};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::projects::project_probe::{ProjectPaths, ProjectProbes};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Runs work that nobody waits for.
pub type SpawnWork = Box<dyn Fn(LocalBoxFuture<'static, ()>)>;

/// Is over when an answer may come.
pub type Wait = Rc<dyn Fn() -> LocalBoxFuture<'static, ()>>;

/// The window, and the main process. What is asked of it is written down. A question with no answer in
/// `answers` never gets one.
pub struct FakeWindow {
    spawn_work: SpawnWork,
    projects: Store<ProjectsState>,
    toasts: RefCell<Option<Toasts>>,
    next_id: Cell<u32>,
    /// By the name of the method in `window.electronAPI`.
    pub answers: RefCell<HashMap<String, Result<Value, String>>>,
    /// Waits before an answer, for one that comes late.
    pub waits: RefCell<HashMap<String, Wait>>,
    pub asked: RefCell<Vec<(&'static str, Value)>>,
}

impl FakeWindow {
    fn call<T: DeserializeOwned + 'static>(&self, name: &'static str, given: Value) -> Answer<T> {
        self.asked.borrow_mut().push((name, given));
        let answer = self.answers.borrow().get(name).cloned();
        let wait = self.waits.borrow().get(name).map(|wait| wait());
        Box::pin(async move {
            // The answer comes after the code that asked has gone on, as the real one does.
            let mut has_waited = false;
            poll_fn(|context| {
                if std::mem::replace(&mut has_waited, true) {
                    return Poll::Ready(());
                }
                context.waker().wake_by_ref();
                Poll::Pending
            })
            .await;
            if let Some(wait) = wait {
                wait.await;
            }
            match answer {
                Some(Ok(value)) => Ok(serde_json::from_value(value).unwrap()),
                Some(Err(message)) => Err(CaughtError {
                    name: Some("Error".to_owned()),
                    message,
                    ..CaughtError::default()
                }),
                None => pending().await,
            }
        })
    }

    pub fn answer(&self, name: impl Into<String>, answer: Value) {
        self.answers.borrow_mut().insert(name.into(), Ok(answer));
    }

    pub fn fail(&self, name: impl Into<String>, message: &str) {
        self.answers
            .borrow_mut()
            .insert(name.into(), Err(message.to_owned()));
    }
}

/// Methods that ask the main process with what they are given.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $type:ty),*) -> $answer:ty = $method:literal;)*) => {
        $(fn $name(&self, $($argument: $type),*) -> Answer<$answer> {
            self.call($method, json!([$($argument),*]))
        })*
    };
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        (self.spawn_work)(work);
    }

    fn now(&self) -> i64 {
        0
    }

    fn current_project(&self) -> Option<OpenProject> {
        let projects = self.projects.get();
        projects
            .current_project
            .as_ref()
            .map(|project| OpenProject {
                id: project.id.clone(),
                path: project.path.clone(),
            })
    }

    fn add_toast(&self, toast: Toast) {
        HooksWindow::add_toast(
            self,
            NewToast {
                reported: toast.reported == Some(true),
                ..NewToast::timed(toast.variant, toast.title, toast.message)
            },
        );
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.asked
            .borrow_mut()
            .push(("report", json!([area, operation])));
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

impl Spawn for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        (self.spawn_work)(work);
    }
}

impl HooksWindow for FakeWindow {
    fn current_project_id(&self) -> Option<String> {
        self.current_project().map(|project| project.id)
    }

    fn add_toast(&self, toast: NewToast) {
        let toasts = self.toasts.borrow().clone().unwrap();
        toasts.add_toast(toast);
    }

    /// In UTC, as the recordings are.
    fn local_time(&self) -> LocalTime {
        LocalTime {
            zone: TimeZone::UTC,
            ..LocalTime::at(0.0)
        }
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        self.asked
            .borrow_mut()
            .push(("openTask", json!([project_id, task_id])));
    }
}

impl AddProjectWindow for FakeWindow {
    asks! {
        fn select_folder(options: &SelectFolderOptions) -> Option<String> = "dialog.selectFolder";
        fn probe_path(path: &str) -> ProjectPathProbe = "projects.probePath";
        fn ensure_git(path: &str) -> ProjectEnsureGitResult = "projects.ensureGit";
        fn open_project_by_path(path: &str, name: &str) -> Option<String> = "projects.openByPath";
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(true))
    }

    fn is_group_collapsed(&self, group_id: &str) -> Option<bool> {
        let projects = self.projects.get();
        let group = projects.groups.iter().find(|group| group.id == group_id);
        group.map(|group| group.is_collapsed)
    }

    fn set_project_group(&self, project_id: &str, group_id: &str) -> LocalBoxFuture<'static, ()> {
        let saved = self.call::<()>("projects.setGroup", json!([project_id, group_id]));
        Box::pin(async move { drop(saved.await) })
    }

    fn toggle_group_collapsed(&self, group_id: &str) -> LocalBoxFuture<'static, ()> {
        let saved = self.call::<()>("projectGroups.setCollapsed", json!([group_id]));
        Box::pin(async move { drop(saved.await) })
    }
}

impl IdWindow for FakeWindow {
    fn new_id(&self) -> String {
        self.next_id.set(self.next_id.get() + 1);
        format!("id-{}", self.next_id.get())
    }
}

impl ConfigWindow for FakeWindow {
    asks! {
        fn config() -> AppConfig = "config.get";
        fn global_config() -> AppConfig = "config.getGlobal";
        fn set_config(patch: &ConfigPatch) -> ConfigSetResult = "config.set";
        fn project_overrides(path: &str) -> Option<ConfigPatch> = "config.getProjectOverridesByPath";
        fn set_project_overrides(path: &str, overrides: &ConfigPatch) -> ConfigSetResult = "config.setProjectOverrides";
        fn save_design_guide(edit: &DesignGuideEdit) -> ConfigSetResult = "config.saveDesignGuide";
        fn app_version() -> String = "app.getVersion";
        fn detect_git(force_refresh: Option<bool>) -> GitDetectResult = "git.detect";
        fn agents(force_refresh: Option<bool>) -> Vec<AgentDetectionInfo> = "agents.list";
    }

    fn set_config_now(&self, _: &ConfigPatch) {}
    fn leave_settings_field(&self) {}
    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn turn_motion(&self, _: bool) {}
}

impl ProjectWindow for FakeWindow {
    asks! {
        fn list_projects() -> Vec<Project> = "projects.list";
        fn create_project(input: &ProjectCreateInput) -> Project = "projects.create";
        fn delete_project(id: &str) -> ProjectDeleteResult = "projects.delete";
        fn open_project(id: &str) -> () = "projects.open";
        fn open_project_row() -> Option<Project> = "projects.getCurrent";
        fn open_project_by_path(path: &str, overrides: Option<&ProjectOpenByPathOverrides>) -> Project = "projects.openByPath";
        fn probe_project_path(path: &str) -> ProjectPathProbe = "projects.probePath";
        fn ensure_git(path: &str) -> ProjectEnsureGitResult = "projects.ensureGit";
        fn reorder_projects(ids: &[String]) -> () = "projects.reorder";
        fn rename_project(id: &str, name: &str) -> Project = "projects.rename";
        fn relocate_project(id: &str, path: &str, options: Option<ProjectRelocateOptions>) -> ProjectRelocateResult = "projects.relocate";
        fn set_project_group(id: &str, group_id: Option<&str>) -> () = "projects.setGroup";
        fn set_project_agent(id: &str, agent: &str) -> Option<Project> = "projects.setDefaultAgent";
        fn set_project_model(id: &str, model: Option<&str>) -> Option<Project> = "projects.setDefaultModel";
        fn set_project_effort(id: &str, effort: Option<&str>) -> Option<Project> = "projects.setDefaultEffort";
        fn paused_tasks() -> PausedTasksByProject = "projects.pausedTasks";
        fn list_boards() -> BoardsByProject = "projectBoards.list";
        fn create_board(project_id: &str, input: &ProjectBoardCreateInput) -> CreatedProjectBoard = "projectBoards.create";
        fn rename_board(project_id: &str, board_id: &str, name: &str) -> RenamedProjectBoard = "projectBoards.rename";
        fn reorder_boards(project_id: &str, ids: &[String]) -> ReorderedProjectBoards = "projectBoards.reorder";
        fn delete_board(project_id: &str, board_id: &str) -> ProjectBoardDeleteResult = "projectBoards.delete";
        fn list_groups() -> Vec<ProjectGroup> = "projectGroups.list";
        fn create_group(input: &ProjectGroupCreateInput) -> ProjectGroup = "projectGroups.create";
        fn update_group(id: &str, name: &str) -> ProjectGroup = "projectGroups.update";
        fn delete_group(id: &str) -> () = "projectGroups.delete";
        fn reorder_groups(ids: &[String]) -> () = "projectGroups.reorder";
        fn set_group_collapsed(id: &str, collapsed: bool) -> () = "projectGroups.setCollapsed";
    }
}

impl SshWindow for FakeWindow {
    asks! {
        fn detect_ssh_client(options: Option<SshDetectClientOptions>) -> SshClientStatus = "ssh.detectClient";
        fn list_ssh_hosts() -> Vec<SshHostStatus> = "ssh.listHosts";
        fn probe_host_key(destination: &str) -> SshHostKeyProbe = "ssh.probeHostKey";
        fn list_ssh_config_hosts() -> Vec<SshConfigHost> = "ssh.listConfigHosts";
        fn add_ssh_host(input: &SshHostAddInput) -> SshHostStatus = "ssh.addHost";
        fn remove_ssh_host(host_id: &str) -> () = "ssh.removeHost";
        fn clear_ssh_host_data(host_id: &str) -> SshClearHostDataResult = "ssh.clearHostData";
        fn update_ssh_host(host_id: &str, input: &SshHostUpdateInput) -> SshHostStatus = "ssh.updateHost";
        fn reconnect_ssh_host(host_id: &str) -> SshHostStatus = "ssh.reconnectHost";
        fn ssh_host_program(host_id: &str) -> SshHostProgram = "ssh.hostProgram";
        fn check_key_file(path: &str) -> () = "ssh.checkKeyFile";
        fn probe_changed_key(host_id: &str) -> SshHostKeyProbe = "ssh.probeChangedKey";
        fn trust_new_key(host_id: &str, shown_fingerprint: &str) -> SshHostStatus = "ssh.trustNewKey";
        fn probe_remote_folder(host_id: &str, path: &str) -> SshRemoteFolderProbe = "ssh.probeRemoteFolder";
        fn list_remote_directories(host_id: &str, path: &str) -> SshDirectoryListing = "ssh.listDirectories";
    }
}

impl LeftoverProcessesWindow for FakeWindow {
    asks! {
        fn stop_leftover_process(id: &str) -> LeftoverStopOutcome = "leftoverProcesses.stop";
        fn check_leftover_processes(ids: &[String]) -> Vec<String> = "leftoverProcesses.check";
    }
}

impl BranchSource for FakeWindow {
    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(self)
    }

    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        self.call("git.listBranches", json!([project_id]))
    }
}

impl BaseRefWindow for FakeWindow {
    asks! {
        fn resolve_ref(reference: &str, project_id: Option<&str>, fetch_tag: bool) -> GitResolveRefResult = "git.resolveRef";
    }
}

impl ProjectPaths for FakeWindow {
    fn probe_path(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        self.call("projects.probePath", json!([project_path]))
    }
}

impl BoardWindow for FakeWindow {
    asks! {
        fn list_tasks() -> Vec<Task> = "tasks.list";
        fn list_archived_tasks() -> Vec<Task> = "tasks.listArchived";
        fn list_archived_preview(limit: u32) -> BoardArchivedPreview = "tasks.listArchivedPreview";
        fn create_task(input: &TaskCreateInput, project_id: Option<&str>) -> Task = "tasks.create";
        fn update_task(input: &TaskUpdateInput, project_id: Option<&str>) -> Task = "tasks.update";
        fn delete_task(id: &str, project_id: Option<&str>) -> () = "tasks.delete";
        fn move_task(input: &TaskMoveInput, project_id: Option<&str>) -> () = "tasks.move";
        fn set_runtime_override(input: &TaskSetRuntimeOverrideInput, project_id: Option<&str>) -> TaskSetRuntimeOverrideResult = "tasks.setRuntimeOverride";
        fn unarchive_task(input: &TaskUnarchiveInput, project_id: Option<&str>) -> Task = "tasks.unarchive";
        fn bulk_delete_tasks(ids: &[String], project_id: Option<&str>) -> TaskBulkDeleteResult = "tasks.bulkDelete";
        fn bulk_unarchive_tasks(ids: &[String], swimlane_id: &str, project_id: Option<&str>) -> () = "tasks.bulkUnarchive";
        fn list_swimlanes() -> Vec<Swimlane> = "swimlanes.list";
        fn create_swimlane(input: &SwimlaneCreateInput, project_id: Option<&str>) -> Swimlane = "swimlanes.create";
        fn update_swimlane(input: &SwimlaneUpdateInput, project_id: Option<&str>) -> Swimlane = "swimlanes.update";
        fn delete_swimlane(id: &str, project_id: Option<&str>) -> () = "swimlanes.delete";
        fn reorder_swimlanes(ids: &[String], project_id: Option<&str>) -> () = "swimlanes.reorder";
        fn list_automations(project_id: Option<&str>) -> Vec<ColumnAutomation> = "automations.list";
        fn replace_automations_for_column(swimlane_id: &str, automations: &[AutomationWriteInput], project_id: Option<&str>) -> () = "automations.replaceForColumn";
        fn run_automation_again(id: &str, task_id: &str, project_id: Option<&str>) -> AutomationRunAgainResult = "automations.runAgain";
        fn board_profiles(project_id: Option<&str>) -> Vec<BoardProfile> = "boardConfig.getBoardProfiles";
        fn set_board_profiles(profiles: &[BoardProfile], project_id: Option<&str>) -> () = "boardConfig.setBoardProfiles";
        fn shortcuts() -> Vec<BoardConfigGetShortcutsResultItem> = "boardConfig.getShortcuts";
        fn last_config_warnings(project_id: &str) -> Vec<String> = "boardConfig.getLastWarnings";
        fn apply_board_config(project_id: &str) -> Vec<String> = "boardConfig.apply";
        fn check_pending_changes(input: &GitPendingChangesInput) -> GitPendingChangesResult = "git.checkPendingChanges";
    }

    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(false))
    }

    fn is_first_run_over(&self) -> bool {
        true
    }

    fn saved_open_board(&self, _: &str) -> Option<String> {
        None
    }

    fn save_open_board(&self, _: &str, _: &str) {}

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn refused_board_move(&self, _: &Task, _: &str, _: &[Shared<Swimlane>]) -> Option<String> {
        None
    }

    fn refuse_restore_if_locked(&self, _: &Task, _: Option<&Swimlane>) -> bool {
        false
    }

    fn is_workflow_lock_message(&self, _: &str, _: &Task) -> bool {
        false
    }

    fn set_spawn_progress(&self, _: &str, _: Option<&str>) {}
    fn set_pending_command_label(&self, _: &str, _: &str) {}
    fn clear_pending_command_label(&self, _: &str) {}
    fn track_feature_used(&self, _: &'static str) {}
    fn invalidate_project(&self, _: &str) {}
    fn end_first_run(&self) {}
    fn show_workflow_refusal(&self, _: &Task, _: &str) {}
}

/// The components of other crates, drawn as the originals draw them.
pub struct FakePieces;

impl Pieces for FakePieces {
    fn base_kind_icon(
        &self,
        kind: GitResolveRefResultOkKind,
        size: f64,
        shows_branch: bool,
    ) -> Element {
        let icon = match kind {
            GitResolveRefResultOkKind::Tag => MILESTONE,
            GitResolveRefResultOkKind::Commit => GIT_COMMIT_HORIZONTAL,
            GitResolveRefResultOkKind::Branch if shows_branch => GIT_BRANCH,
            GitResolveRefResultOkKind::Branch => return VNode::empty(),
        };
        rsx! {
            Icon { icon, size, class: "shrink-0" }
        }
    }

    fn reported_error(&self, error: &str, test_id: &'static str) -> Element {
        rsx! {
            div { class: "mt-1 flex",
                span {
                    class: "select-text rounded border border-edge px-2 py-px text-xs leading-[18px] text-fg-muted [overflow-wrap:anywhere]",
                    "data-testid": test_id,
                    {ipc_error::capitalize_first_word(error)}
                }
            }
        }
    }

    fn select(&self, field: SelectField) -> Element {
        let faded = if field.disabled { " opacity-60" } else { "" };
        rsx! {
            div { class: "{field.wrapper_class}{faded}",
                select {
                    disabled: field.disabled,
                    onchange: move |event| field.onchange.call(event.value()),
                    class: field.class,
                    ..field.attributes,
                    for (value, text) in field.options {
                        option { selected: value == field.value, value, {text} }
                    }
                }
                Icon {
                    icon: CHEVRON_DOWN,
                    size: 16.0,
                    class: "absolute right-3 top-1/2 -translate-y-1/2 text-fg-muted pointer-events-none",
                }
            }
        }
    }
}

/// A page where no time passes.
pub struct StillPage;

impl Timers for StillPage {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        0
    }

    fn clear_timeout(&self, _: TimerId) {}
}

impl Clock for StillPage {
    fn now(&self) -> i64 {
        0
    }
}

/// What other crates give the dialogs.
#[derive(Default)]
pub struct FakeElsewhere {
    pub now: Cell<f64>,
    pub is_agent_working: Cell<bool>,
    app: RefCell<Option<DialogsApp>>,
}

impl Elsewhere for FakeElsewhere {
    fn use_now(&self, _tick_ms: u32) -> f64 {
        self.now.get()
    }

    /// Another board's facts never arrive.
    fn use_task_board_facts(
        &self,
        project_id: Option<&str>,
        board_id: Option<&str>,
    ) -> TaskBoardFacts {
        let app = self.app.borrow().clone().unwrap();
        let projects = use_store(app.projects.store(), |state| {
            (state.current_project.clone(), state.projects.clone())
        });
        let board = use_store(app.board.store(), |state| {
            (state.swimlanes.clone(), state.board_profiles.clone())
        });
        let configs = use_store(app.configs.store(), |state| {
            (state.config.clone(), state.global_config.clone())
        });
        let (open_project, projects) = projects;
        let is_open_board = project_id.is_none_or(|id| {
            open_project
                .as_ref()
                .is_some_and(|project| project.id == id)
        });
        let config = if is_open_board { configs.0 } else { configs.1 };
        let mut lanes = board.0.iter().filter(|_| is_open_board);
        let is_todo = |lane: &&Shared<Swimlane>| {
            lane.role == Some(SwimlaneRole::Todo.into())
                && board_id.is_none_or(|id| lane.board_id == id)
        };
        TaskBoardFacts {
            project: if is_open_board {
                open_project
            } else {
                let mut projects = projects.iter();
                projects
                    .find(|project| Some(project.id.as_str()) == project_id)
                    .cloned()
            },
            todo_lane: lanes.find(is_todo).cloned(),
            board_profiles: if is_open_board {
                board.1
            } else {
                Shared::default()
            },
            default_base_branch: config.git.default_base_branch.clone(),
            worktrees_enabled: config.git.worktrees_enabled,
            agent_execution: config.agent.execution.clone(),
            permission_mode: config.agent.permission_mode.clone(),
            is_open_board,
            is_loading: !is_open_board,
        }
    }

    fn use_workflow_agent_working(&self, workflow_id: Option<&str>) -> bool {
        workflow_id.is_some() && self.is_agent_working.get()
    }

    fn changes_panel(&self, panel: ChangesPanel, empty_message: String) -> Element {
        rsx! {
            {given_to_changes_panel(&panel, &empty_message)}
        }
    }
}

/// What the panel is given, as its stand-in in `fixtures/stand-ins/` writes it.
fn given_to_changes_panel(panel: &ChangesPanel, empty_message: &str) -> String {
    let mut given = json!({
        "taskId": panel.task.id, "entityId": panel.entity_id, "scrollKey": panel.scroll_key, "projectPath": panel.project_path,
        "worktreePath": panel.worktree_path, "baseBranch": panel.base_branch, "emptyMessage": empty_message,
        "filePopOutParams": panel.file_pop_out_params,
    });
    if panel.worktree_path.is_none() {
        given.as_object_mut().unwrap().shift_remove("worktreePath");
    }
    given.to_string()
}

/// A task with nothing in it but `more`.
pub fn task(more: &Value) -> Shared<Task> {
    let mut row = json!({
        "id": "t", "display_id": 7, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "lane", "position": 0, "labels": [], "priority": 0, "run_mode": "column_settings",
        "automations_disabled": false, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "attachment_count": 0, "created_at": "", "updated_at": "",
    });
    let empty = [
        "agent",
        "session_id",
        "worktree_path",
        "worktree_folder",
        "worktree_skip_reason",
        "branch_name",
        "pr_number",
        "pr_url",
        "pr_state",
        "pr_merge_readiness",
        "pr_head_sha",
        "pr_head_branch",
        "pr_head_repository",
        "pr_maintainer_can_push",
        "pr_head_local_sha",
        "head_sha",
        "pushed_branch",
        "external_id",
        "external_source",
        "external_url",
        "base_branch",
        "resolved_base_branch",
        "use_worktree",
        "model_override",
        "effort_override",
        "agent_override",
        "permission_mode",
        "auto_command",
        "auto_command_state",
        "auto_command_text",
        "auto_command_error",
        "auto_command_at",
        "detail_view_state",
        "profile_id",
        "workflow_id",
        "workflow_project_id",
        "route_start_swimlane_id",
        "route_last_swimlane_id",
        "canvas_x",
        "canvas_y",
        "plan_approval",
        "archived_at",
    ];
    let fields = row.as_object_mut().unwrap();
    fields.extend(empty.map(|name| (name.to_owned(), Value::Null)));
    fields.extend(more.as_object().unwrap().clone());
    Shared::new(serde_json::from_value(row).unwrap())
}

#[derive(Clone)]
pub struct FakeApp {
    pub window: Rc<FakeWindow>,
    pub elsewhere: Rc<FakeElsewhere>,
    pub toasts: Toasts,
    pub recheck: LeftoverRecheckPage,
    pub branches: BranchSettingsPage,
    pub pieces: DialogPieces,
    pub add_project: AddProject,
    pub app: DialogsApp,
}

impl FakeApp {
    pub fn new(spawn_work: SpawnWork) -> Self {
        let project_state = Store::default();
        let window = Rc::new(FakeWindow {
            spawn_work,
            projects: project_state.clone(),
            toasts: RefCell::default(),
            next_id: Cell::default(),
            answers: RefCell::default(),
            waits: RefCell::default(),
            asked: RefCell::default(),
        });
        let configs = Configs::new(Store::new(ConfigState::default()), window.clone());
        let toasts = Toasts::new(Store::default(), window.clone(), configs.clone());
        window.toasts.replace(Some(toasts.clone()));
        let projects = Projects::new(project_state, window.clone(), configs.clone());
        let leftovers = LeftoverProcesses::new(Store::default(), window.clone());
        let elsewhere = Rc::new(FakeElsewhere::default());
        let page = Rc::new(StillPage);
        let recheck = LeftoverRecheckPage {
            leftovers: leftovers.clone(),
            toasts: toasts.store().clone(),
            timers: page.clone(),
            clock: page,
            spawn: window.clone(),
        };
        let still = Rc::new(StillPage);
        let branches = BranchSettingsPage {
            window: window.clone(),
            branches: Rc::new(GitBranches::new(
                window.clone(),
                still.clone(),
                window.clone(),
            )),
            probes: ProjectProbes::new(window.clone(), still, window.clone()),
            base_refs: BaseRefs::new(window.clone()),
        };
        let hosts = SshHosts::new(
            Store::new(SshState::default()),
            window.clone(),
            projects.clone(),
        );
        let add_project = AddProject {
            window: window.clone(),
            ssh: hosts.store().clone(),
        };
        let sessions = Store::default();
        let app = DialogsApp::new(DialogsParts {
            window: window.clone(),
            hosts: hosts.clone(),
            board: Board::new(Store::default(), sessions.clone(), window.clone()),
            configs,
            projects,
            leftovers,
            sessions,
            workflows: Store::default(),
            elsewhere: elsewhere.clone(),
        });
        elsewhere.app.replace(Some(app.clone()));
        Self {
            window,
            elsewhere,
            toasts,
            recheck,
            branches,
            pieces: DialogPieces(Rc::new(FakePieces)),
            add_project,
            app,
        }
    }

    /// Gives a page all it asks for.
    pub fn provide(&self) {
        use_context_provider(|| self.recheck.clone());
        use_context_provider(|| self.branches.clone());
        use_context_provider(|| self.branches.base_refs.clone());
        use_context_provider(|| self.pieces.clone());
        use_context_provider(|| self.add_project.clone());
        use_dialogs_app_provider(|| self.app.clone());
    }

    /// The titles and bodies of the toasts, by variant.
    pub fn shown_toasts(&self) -> Vec<Value> {
        let toasts = self.toasts.get();
        let shown = toasts.toasts.iter();
        shown
            .map(|toast| json!([toast.variant, toast.title, toast.message]))
            .collect()
    }

    /// The methods that were asked for since the last call.
    pub fn asked(&self) -> Vec<Value> {
        let asked = self.window.asked.take().into_iter();
        asked.map(|(name, given)| json!([name, given])).collect()
    }
}

/// Runs a test's work when the test says so.
#[derive(Default, Clone)]
pub struct Queue(Rc<RefCell<Vec<LocalBoxFuture<'static, ()>>>>);

impl Queue {
    pub fn app(&self) -> FakeApp {
        FakeApp::new(self.spawn_work())
    }

    /// For an app that has this one inside.
    pub fn spawn_work(&self) -> SpawnWork {
        let queue = self.clone();
        Box::new(move |work| queue.0.borrow_mut().push(work))
    }

    /// Lets all work that can go on, go on.
    pub fn run(&self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..30 {
            let work = self.0.take();
            let unfinished = work.into_iter().filter_map(|mut work| {
                work.as_mut()
                    .poll(&mut context)
                    .is_pending()
                    .then_some(work)
            });
            let unfinished: Vec<_> = unfinished.collect();
            self.0.borrow_mut().splice(0..0, unfinished);
        }
    }
}

pub fn project(id: &str, name: &str, path: &str) -> Shared<Project> {
    let row = json!({
        "id": id, "name": name, "path": path, "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-11-02T09:00:00.000Z", "created_at": "2026-11-02T09:00:00.000Z",
    });
    Shared::new(serde_json::from_value(row).unwrap())
}
