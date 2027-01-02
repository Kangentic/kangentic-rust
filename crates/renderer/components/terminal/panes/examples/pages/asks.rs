//! What the stores of the terminals ask of the app, each by its name in `window.electronAPI`, so that a walk hears it
//! and answers it. With no walk nothing answers.

use std::cell::Cell;
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores::accounts::AccountsWindow;
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::monitor::MonitorWindow;
use kangentic_ui_stores::projects::ProjectWindow;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{
    Answer, FailureText, OpenProject, Toast, ToastVariant, Window,
};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_text::page::Timers;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::board::main_process::MainProcess;

/// The time of a page. One that is held goes on when a walk says so.
pub struct PageTime {
    held: Option<LocalTime>,
    passed: Cell<f64>,
}

impl PageTime {
    pub fn new(held: Option<LocalTime>) -> Self {
        Self {
            held,
            passed: Cell::new(0.0),
        }
    }

    pub fn pass(&self, milliseconds: f64) {
        self.passed.set(self.passed.get() + milliseconds);
    }

    pub fn here(&self) -> LocalTime {
        let Some(held) = self.held.clone() else {
            return LocalTime::now();
        };
        LocalTime {
            now: held.now + self.passed.get(),
            ..held
        }
    }
}

impl Clock for PageTime {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in whole milliseconds"
    )]
    fn now(&self) -> i64 {
        self.here().now as i64
    }
}

pub struct Asks {
    /// The board's app, whose stores these are.
    pub page: BoardPage,
    pub main: Rc<MainProcess>,
    pub time: Rc<PageTime>,
    pub timers: PageTimers,
}

impl Asks {
    fn ask<T: DeserializeOwned + 'static>(&self, name: &'static str, asked: Value) -> Answer<T> {
        self.main.answer(name, asked).unwrap_or_else(|| {
            Box::pin(ready(Err(CaughtError {
                message: "Nothing answers here".to_owned(),
                ..CaughtError::default()
            })))
        })
    }
}

/// Functions by their names in `window.electronAPI`.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $kind:ty),*) $call:literal -> $answer:ty;)*) => {
        $(fn $name(&self, $($argument: $kind),*) -> Answer<$answer> {
            self.ask($call, json!([$($argument),*]))
        })*
    };
}

impl Window for Asks {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.page.window.spawn(work);
    }

    fn now(&self) -> i64 {
        Clock::now(&*self.time)
    }

    fn current_project(&self) -> Option<OpenProject> {
        self.page.window.current_project()
    }

    fn add_toast(&self, toast: Toast) {
        self.page.window.add_toast(toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.page.window.report_failure(area, operation, error);
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        self.page.window.describe_error(error)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        self.page.window.failure_text(error, reason_fallback)
    }

    fn as_sentence(&self, reason: &str) -> String {
        self.page.window.as_sentence(reason)
    }
}

impl BoardWindow for Asks {
    asks! {
        fn list_tasks() "tasks.list" -> Vec<Task>;
        fn list_archived_tasks() "tasks.listArchived" -> Vec<Task>;
        fn list_archived_preview(limit: u32) "tasks.listArchivedPreview" -> BoardArchivedPreview;
        fn create_task(input: &TaskCreateInput, project_id: Option<&str>) "tasks.create" -> Task;
        fn update_task(input: &TaskUpdateInput, project_id: Option<&str>) "tasks.update" -> Task;
        fn delete_task(task_id: &str, project_id: Option<&str>) "tasks.delete" -> ();
        fn move_task(input: &TaskMoveInput, project_id: Option<&str>) "tasks.move" -> ();
        fn set_runtime_override(input: &TaskSetRuntimeOverrideInput, project_id: Option<&str>) "tasks.setRuntimeOverride" -> TaskSetRuntimeOverrideResult;
        fn unarchive_task(input: &TaskUnarchiveInput, project_id: Option<&str>) "tasks.unarchive" -> Task;
        fn bulk_delete_tasks(task_ids: &[String], project_id: Option<&str>) "tasks.bulkDelete" -> TaskBulkDeleteResult;
        fn bulk_unarchive_tasks(task_ids: &[String], target_swimlane_id: &str, project_id: Option<&str>) "tasks.bulkUnarchive" -> ();
        fn list_swimlanes() "swimlanes.list" -> Vec<Swimlane>;
        fn create_swimlane(input: &SwimlaneCreateInput, project_id: Option<&str>) "swimlanes.create" -> Swimlane;
        fn update_swimlane(input: &SwimlaneUpdateInput, project_id: Option<&str>) "swimlanes.update" -> Swimlane;
        fn delete_swimlane(swimlane_id: &str, project_id: Option<&str>) "swimlanes.delete" -> ();
        fn reorder_swimlanes(swimlane_ids: &[String], project_id: Option<&str>) "swimlanes.reorder" -> ();
        fn list_automations(project_id: Option<&str>) "automations.list" -> Vec<ColumnAutomation>;
        fn replace_automations_for_column(swimlane_id: &str, automations: &[AutomationWriteInput], project_id: Option<&str>) "automations.replaceForColumn" -> ();
        fn run_automation_again(automation_id: &str, task_id: &str, project_id: Option<&str>) "automations.runAgain" -> AutomationRunAgainResult;
        fn board_profiles(project_id: Option<&str>) "boardConfig.getBoardProfiles" -> Vec<BoardProfile>;
        fn set_board_profiles(profiles: &[BoardProfile], project_id: Option<&str>) "boardConfig.setBoardProfiles" -> ();
        fn shortcuts() "boardConfig.getShortcuts" -> Vec<BoardConfigGetShortcutsResultItem>;
        fn last_config_warnings(project_id: &str) "boardConfig.getLastWarnings" -> Vec<String>;
        fn apply_board_config(project_id: &str) "boardConfig.apply" -> Vec<String>;
        fn check_pending_changes(input: &GitPendingChangesInput) "git.checkPendingChanges" -> GitPendingChangesResult;
    }

    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn track_feature_used(&self, feature: &'static str) {
        self.main
            .tell("analytics.trackFeatureUsed", json!([feature]));
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(false))
    }

    fn invalidate_project(&self, _: &str) {}

    fn is_first_run_over(&self) -> bool {
        true
    }

    fn end_first_run(&self) {}

    fn saved_open_board(&self, _: &str) -> Option<String> {
        None
    }

    fn save_open_board(&self, _: &str, _: &str) {}

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        self.page.session_replica.set_spawn_progress(task_id, label);
    }

    fn set_pending_command_label(&self, task_id: &str, label: &str) {
        self.page
            .session_replica
            .set_pending_command_label(task_id, label);
    }

    fn clear_pending_command_label(&self, task_id: &str) {
        self.page
            .session_replica
            .clear_pending_command_label(task_id);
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

    fn show_workflow_refusal(&self, _: &Task, _: &str) {}
}

impl SessionWindow for Asks {
    asks! {
        fn spawn_transient(input: SpawnTransientSessionInput) "sessions.spawnTransient" -> SpawnTransientSessionResult;
        fn kill_transient(session_id: &str, respawn: bool) "sessions.killTransient" -> ();
        fn set_transient_branch(session_id: &str, branch: &str) "sessions.setTransientBranch" -> ();
        fn inject_settings(input: SessionInjectSettingsInput) "sessions.injectSettings" -> SessionInjectSettingsResult;
        fn start_shell(project_id: &str, owner: &ShellPaneOwner) "sessions.startShell" -> Session;
        fn worktree_head(path: &str) "git.worktreeHead" -> GitWorktreeHeadResult;
        fn save_detail_view_state(task_id: &str, state: &TaskDetailViewState, project_id: Option<&str>) "tasks.setDetailViewState" -> ();
        fn crashed_surfaces() "browser.getCrashedSurfaces" -> IndexMap<String, BrowserCrashKind>;
        fn offscreen_surfaces() "browser.getOffscreenSurfaces" -> Vec<BrowserOffscreenSurface>;
    }

    fn upsert_session(&self, _: &Shared<Session>) {}

    fn claim_arrival_focus(&self, _: &str) {}

    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        false
    }

    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        ArtifactNotesDraft {
            notes: Vec::new(),
            pending: None,
        }
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.timers.set_timeout(delay_ms.into(), ring).into()
    }

    fn clear_timer(&self, timer: u64) {
        if let Ok(timer) = timer.try_into() {
            self.timers.clear_timeout(timer);
        }
    }
}

impl ProjectWindow for Asks {
    asks! {
        fn list_projects() "projects.list" -> Vec<Project>;
        fn create_project(input: &ProjectCreateInput) "projects.create" -> Project;
        fn delete_project(id: &str) "projects.delete" -> ProjectDeleteResult;
        fn open_project(id: &str) "projects.open" -> ();
        fn open_project_row() "projects.getCurrent" -> Option<Project>;
        fn open_project_by_path(path: &str, overrides: Option<&ProjectOpenByPathOverrides>) "projects.openByPath" -> Project;
        fn probe_project_path(path: &str) "projects.probePath" -> ProjectPathProbe;
        fn ensure_git(path: &str) "projects.ensureGit" -> ProjectEnsureGitResult;
        fn reorder_projects(ids: &[String]) "projects.reorder" -> ();
        fn rename_project(id: &str, name: &str) "projects.rename" -> Project;
        fn relocate_project(id: &str, path: &str, options: Option<ProjectRelocateOptions>) "projects.relocate" -> ProjectRelocateResult;
        fn set_project_group(id: &str, group_id: Option<&str>) "projects.setGroup" -> ();
        fn set_project_agent(id: &str, agent: &str) "projects.setDefaultAgent" -> Option<Project>;
        fn set_project_model(id: &str, model: Option<&str>) "projects.setDefaultModel" -> Option<Project>;
        fn set_project_effort(id: &str, effort: Option<&str>) "projects.setDefaultEffort" -> Option<Project>;
        fn paused_tasks() "projects.pausedTasks" -> PausedTasksByProject;
        fn list_boards() "projectBoards.list" -> BoardsByProject;
        fn create_board(project_id: &str, input: &ProjectBoardCreateInput) "projectBoards.create" -> CreatedProjectBoard;
        fn rename_board(project_id: &str, board_id: &str, name: &str) "projectBoards.rename" -> RenamedProjectBoard;
        fn reorder_boards(project_id: &str, ids: &[String]) "projectBoards.reorder" -> ReorderedProjectBoards;
        fn delete_board(project_id: &str, board_id: &str) "projectBoards.delete" -> ProjectBoardDeleteResult;
        fn list_groups() "projectGroups.list" -> Vec<ProjectGroup>;
        fn create_group(input: &ProjectGroupCreateInput) "projectGroups.create" -> ProjectGroup;
        fn update_group(id: &str, name: &str) "projectGroups.update" -> ProjectGroup;
        fn delete_group(id: &str) "projectGroups.delete" -> ();
        fn reorder_groups(ids: &[String]) "projectGroups.reorder" -> ();
        fn set_group_collapsed(id: &str, collapsed: bool) "projectGroups.setCollapsed" -> ();
    }
}

impl AccountsWindow for Asks {
    asks! {
        fn accounts() "accounts.list" -> AgentAccountsList;
        fn refresh_account_usage() "accounts.refreshUsage" -> ();
        fn start_account_login(request: &AgentAccountLoginRequest) "accounts.startLogin" -> AgentAccountLoginStart;
        fn cancel_account_login(login_id: &str) "accounts.cancelLogin" -> ();
        fn reorder_accounts(agent: &str, ordered_ids: &[String]) "accounts.reorder" -> ();
        fn switch_account(account_id: &str) "accounts.switchTo" -> AgentAccountSwitchResult;
        fn remove_account(account_id: &str) "accounts.remove" -> ();
        fn check_account_plan(account_id: &str) "accounts.checkPlan" -> AgentAccountPlanCheckResult;
    }

    /// No terminal switches an account.
    fn account_switch_toast(&self, _: &AgentAccountSwitchResult) -> Toast {
        Toast::new(ToastVariant::Info, String::new(), String::new())
    }

    fn plan_still_refused_toast(&self, _: &AgentAccountPlanCheckResult) -> Toast {
        Toast::new(ToastVariant::Warning, String::new(), String::new())
    }
}

impl ConfigWindow for Asks {
    asks! {
        fn config() "config.get" -> AppConfig;
        fn global_config() "config.getGlobal" -> AppConfig;
        fn set_config(patch: &ConfigPatch) "config.set" -> ConfigSetResult;
        fn project_overrides(project_path: &str) "config.getProjectOverridesByPath" -> Option<ConfigPatch>;
        fn set_project_overrides(project_path: &str, overrides: &ConfigPatch) "config.setProjectOverridesByPath" -> ConfigSetResult;
        fn save_design_guide(edit: &DesignGuideEdit) "localArtifacts.saveDesignGuide" -> ConfigSetResult;
        fn app_version() "app.getVersion" -> String;
        fn detect_git(force_refresh: Option<bool>) "git.detect" -> GitDetectResult;
        fn agents(force_refresh: Option<bool>) "agents.list" -> Vec<AgentDetectionInfo>;
    }

    fn set_config_now(&self, patch: &ConfigPatch) {
        self.main.tell("config.setSync", json!([patch]));
    }

    fn leave_settings_field(&self) {}

    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn turn_motion(&self, _: bool) {}
}

impl FeatureWindow for Asks {
    fn track_feature_used(&self, feature: &'static str) {
        BoardWindow::track_feature_used(self, feature);
    }
}

impl MonitorWindow for Asks {
    asks! {
        fn monitor_snapshot() "monitor.getSnapshot" -> MonitorSnapshot;
        fn subscribe_monitor() "monitor.subscribe" -> MonitorSnapshot;
        fn unsubscribe_monitor() "monitor.unsubscribe" -> ();
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        SessionWindow::set_timer(self, delay_ms, ring)
    }

    fn clear_timer(&self, timer: u64) {
        SessionWindow::clear_timer(self, timer);
    }
}
