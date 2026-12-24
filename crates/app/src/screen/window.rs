//! The window behind the stores: each question goes to the core as the original's message, and what the original
//! asks of the page or of another store is done here. No decision is made in it.

use std::cell::{Cell, RefCell};
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::{
    agents, analytics, app, automations, backlog, board_config, browser, config, dialog, git,
    leftover_processes, local_artifacts, pop_out, project_groups, projects, sessions, ssh, swimlanes, tasks,
    updater, workflows,
};
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_helpers_board::board_workflow::is_workflow_lock_message;
use kangentic_ui_helpers_board::git_branches::{BranchSource, BranchesAnswer};
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_helpers_text::page::Timers;
use kangentic_ui_helpers_text::project_probe::ProjectPaths;
use kangentic_ui_helpers_text::workflow_refusal::{
    WorkflowStores, board_workflow_now, refuse_restore_if_locked, refused_board_move, show_workflow_refusal,
};
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::use_add_project::AddProjectWindow;
use kangentic_ui_hooks::use_base_ref_kind::BaseRefWindow;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::backlog::BacklogWindow;
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::leftover_processes::LeftoverProcessesWindow;
use kangentic_ui_stores::pop_out::PopOutWindow;
use kangentic_ui_stores::pr_sign_in::PrSignInWindow;
use kangentic_ui_stores::projects::{OpenProjectOutcome, ProjectWindow};
use kangentic_ui_stores::sessions::SessionReplicaWindow;
use kangentic_ui_stores::ssh::SshWindow;
use kangentic_ui_stores::toasts::{Callback, NewToast};
use kangentic_ui_stores::updater::UpdaterWindow;
use kangentic_ui_stores::workflows::{BlockerCard, TerminalGrid, WorkflowTaskEdit, WorkflowWindow};
use kangentic_ui_stores::workflows_page::WorkflowsPageWindow;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::screen::{Screens, ask};
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window, parse_error};
use serde::de::DeserializeOwned;
use serde_json::Value;
use wasm_bindgen::JsCast;

/// Where the page keeps its theme for the next start.
const THEME_KEY: &str = "kng-resolved-theme";

type HearsProgress = Rc<dyn Fn(TaskBulkDeleteProgress)>;

/// See the head of this file. There is one for the whole page.
pub struct AppWindow {
    core: Core,
    screens: Screens,
    timers: PageTimers,
    /// Set once the page is made, which needs the window first.
    page: RefCell<Option<BoardPage>>,
    hear_progress: Rc<RefCell<Vec<(u64, HearsProgress)>>>,
    last_listener: Cell<u64>,
}

impl AppWindow {
    pub fn new(core: Core) -> Self {
        Self {
            core,
            screens: Screens::here(),
            timers: PageTimers::default(),
            page: RefCell::default(),
            hear_progress: Rc::default(),
            last_listener: Cell::default(),
        }
    }

    pub fn show(&self, page: BoardPage) {
        self.page.replace(Some(page));
    }

    fn page(&self) -> Option<BoardPage> {
        self.page.borrow().clone()
    }

    /// The page, as what a workflow's refusal reads.
    fn stores(&self) -> Option<Rc<dyn WorkflowStores>> {
        let page = self.page()?;
        Some(Rc::new(page))
    }

    /// Asks at once, whether or not anybody waits for the answer.
    fn ask<Message: Request>(&self, message: Message) -> Answer<Message::Answer> {
        Box::pin(ask(&self.core, |rest| self.screens.spawn(rest), message))
    }

    /// Asks, and wants to know only that it was done.
    fn ask_done<Message: Request>(&self, message: Message) -> Answer<()> {
        let answer = self.ask(message);
        Box::pin(async move { answer.await.map(drop) })
    }

    /// Asks with what the store holds as plain JSON.
    fn ask_with<Input: DeserializeOwned, Message: Request>(
        &self,
        input: Value,
        message: impl FnOnce(Input) -> Message,
    ) -> Answer<Message::Answer> {
        match serde_json::from_value(input) {
            Ok(input) => self.ask(message(input)),
            Err(error) => Box::pin(ready(Err(parse_error(&error)))),
        }
    }

    /// Tells everybody who follows the deletion of many tasks how far it is.
    pub fn tell_progress(&self, progress: &TaskBulkDeleteProgress) {
        // One of them can end its own following.
        let listeners = self.hear_progress.borrow().clone();
        for (_, hear) in listeners {
            hear(progress.clone());
        }
    }
}

fn owned(text: Option<&str>) -> Option<String> {
    text.map(str::to_owned)
}

fn some_project(answer: Answer<Project>) -> Answer<Option<Project>> {
    Box::pin(async move { answer.await.map(Some) })
}

fn cols_and_rows(grid: Option<TerminalGrid>) -> (Option<Number>, Option<Number>) {
    (
        grid.map(|grid| u32::from(grid.cols).into()),
        grid.map(|grid| u32::from(grid.rows).into()),
    )
}

/// Functions that each send one message.
macro_rules! asks {
    ($(fn $name:ident($this:ident $(, $argument:ident: $kind:ty)*) -> $answer:ty = $message:expr;)*) => {
        $(fn $name(&self $(, $argument: $kind)*) -> Answer<$answer> {
            let $this = self;
            $this.ask($message)
        })*
    };
}

impl Window for AppWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    #[expect(clippy::cast_possible_truncation, reason = "a time in whole milliseconds")]
    fn now(&self) -> i64 {
        js_sys::Date::now() as i64
    }

    fn current_project(&self) -> Option<OpenProject> {
        let page = self.page.borrow();
        let state = page.as_ref()?.projects.get();
        state.current_project.as_ref().map(|project| OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        let Some(page) = self.page() else { return };
        let opener = page.clone();
        let on_open = toast
            .opens
            .map(|task| Callback::new(move || opener.open_task(&task.project_id, &task.task_id)));
        page.toasts.add_toast(NewToast {
            on_open,
            reported: toast.reported == Some(true),
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        });
    }

    /// The port sends nothing, so it is only written down.
    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        tracing::warn!(area, operation, name = ?error.name, "an action failed");
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let told = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: told.message,
            reported: told.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

impl Spawn for AppWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }
}

impl HooksWindow for AppWindow {
    fn current_project_id(&self) -> Option<String> {
        self.current_project().map(|project| project.id)
    }

    fn add_toast(&self, toast: NewToast) {
        if let Some(page) = self.page() {
            page.toasts.add_toast(toast);
        }
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        if let Some(page) = self.page() {
            page.open_task(project_id, task_id);
        }
    }
}

impl SessionWindow for AppWindow {
    asks! {
        fn spawn_transient(this, input: SpawnTransientSessionInput) -> SpawnTransientSessionResult
            = sessions::SpawnTransient { input };
        fn kill_transient(this, session_id: &str, respawn: bool) -> () = sessions::KillTransient {
            session_id: session_id.to_owned(),
            options: Some(SessionsKillTransientOptions { respawn: Some(respawn) }),
        };
        fn set_transient_branch(this, session_id: &str, branch: &str) -> () = sessions::SetTransientBranch {
            session_id: session_id.to_owned(),
            branch: branch.to_owned(),
        };
        fn inject_settings(this, input: SessionInjectSettingsInput) -> SessionInjectSettingsResult
            = sessions::InjectSettings { input };
        fn start_shell(this, project_id: &str, owner: &ShellPaneOwner) -> Session = sessions::StartShell {
            project_id: project_id.to_owned(),
            owner: owner.clone(),
        };
        fn worktree_head(this, path: &str) -> GitWorktreeHeadResult
            = git::WorktreeHead { input: GitWorktreeHeadInput { path: path.to_owned() } };
        fn save_detail_view_state(this, task_id: &str, state: &TaskDetailViewState, project_id: Option<&str>) -> ()
            = tasks::SetDetailViewState {
                task_id: task_id.to_owned(),
                state: Some(state.clone()),
                project_id: owned(project_id),
            };
        fn crashed_surfaces(this) -> IndexMap<String, BrowserCrashKind> = browser::GetCrashedSurfaces {};
        fn offscreen_surfaces(this) -> Vec<BrowserOffscreenSurface> = browser::GetOffscreenSurfaces {};
    }

    fn upsert_session(&self, session: &Shared<Session>) {
        if let Some(page) = self.page() {
            page.session_replica.upsert_session(session);
        }
    }

    /// The only terminal here is the one in the task's window, which nobody waits for.
    fn claim_arrival_focus(&self, _: &str) {}

    /// The app has one window.
    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        false
    }

    /// Nothing here writes notes on an artifact.
    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        ArtifactNotesDraft {
            notes: Vec::new(),
            pending: None,
        }
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.timers.set_timeout(f64::from(delay_ms), ring).into()
    }

    fn clear_timer(&self, timer: u64) {
        if let Ok(timer) = timer.try_into() {
            self.timers.clear_timeout(timer);
        }
    }
}

impl BoardWindow for AppWindow {
    asks! {
        fn list_tasks(this) -> Vec<Task> = tasks::List { swimlane_id: None };
        fn list_archived_tasks(this) -> Vec<Task> = tasks::ListArchived {};
        fn list_archived_preview(this, limit: u32) -> BoardArchivedPreview
            = tasks::ListArchivedPreview { limit: limit.into() };
        fn create_task(this, input: &TaskCreateInput, project_id: Option<&str>) -> Task
            = tasks::Create { input: input.clone(), project_id: owned(project_id) };
        fn update_task(this, input: &TaskUpdateInput, project_id: Option<&str>) -> Task
            = tasks::Update { input: input.clone(), project_id: owned(project_id) };
        fn delete_task(this, id: &str, project_id: Option<&str>) -> ()
            = tasks::Delete { id: id.to_owned(), project_id: owned(project_id) };
        fn move_task(this, input: &TaskMoveInput, project_id: Option<&str>) -> ()
            = tasks::Move { input: input.clone(), project_id: owned(project_id) };
        fn set_runtime_override(this, input: &TaskSetRuntimeOverrideInput, project_id: Option<&str>)
            -> TaskSetRuntimeOverrideResult
            = tasks::SetRuntimeOverride { input: input.clone(), project_id: owned(project_id) };
        fn unarchive_task(this, input: &TaskUnarchiveInput, project_id: Option<&str>) -> Task
            = tasks::Unarchive { input: input.clone(), project_id: owned(project_id) };
        fn bulk_delete_tasks(this, ids: &[String], project_id: Option<&str>) -> TaskBulkDeleteResult
            = tasks::BulkDelete { ids: ids.to_vec(), project_id: owned(project_id) };
        fn bulk_unarchive_tasks(this, ids: &[String], swimlane_id: &str, project_id: Option<&str>) -> ()
            = tasks::BulkUnarchive {
                ids: ids.to_vec(),
                target_swimlane_id: swimlane_id.to_owned(),
                project_id: owned(project_id),
            };
        fn list_swimlanes(this) -> Vec<Swimlane> = swimlanes::List { project_id: None };
        fn create_swimlane(this, input: &SwimlaneCreateInput, project_id: Option<&str>) -> Swimlane
            = swimlanes::Create { input: input.clone(), project_id: owned(project_id) };
        fn update_swimlane(this, input: &SwimlaneUpdateInput, project_id: Option<&str>) -> Swimlane
            = swimlanes::Update { input: input.clone(), project_id: owned(project_id) };
        fn delete_swimlane(this, id: &str, project_id: Option<&str>) -> ()
            = swimlanes::Delete { id: id.to_owned(), project_id: owned(project_id) };
        fn reorder_swimlanes(this, ids: &[String], project_id: Option<&str>) -> ()
            = swimlanes::Reorder { ids: ids.to_vec(), project_id: owned(project_id) };
        fn list_automations(this, project_id: Option<&str>) -> Vec<ColumnAutomation>
            = automations::List { project_id: owned(project_id) };
        fn run_automation_again(this, id: &str, task_id: &str, project_id: Option<&str>) -> AutomationRunAgainResult
            = automations::RunAgain {
                automation_id: id.to_owned(),
                task_id: task_id.to_owned(),
                project_id: owned(project_id),
            };
        fn board_profiles(this, project_id: Option<&str>) -> Vec<BoardProfile>
            = board_config::GetBoardProfiles { project_id: owned(project_id) };
        fn set_board_profiles(this, profiles: &[BoardProfile], project_id: Option<&str>) -> ()
            = board_config::SetBoardProfiles { profiles: profiles.to_vec(), project_id: owned(project_id) };
        fn shortcuts(this) -> Vec<BoardConfigGetShortcutsResultItem> = board_config::GetShortcuts {};
        fn last_config_warnings(this, project_id: &str) -> Vec<String>
            = board_config::GetLastWarnings { project_id: project_id.to_owned() };
        fn apply_board_config(this, project_id: &str) -> Vec<String>
            = board_config::Apply { project_id: project_id.to_owned() };
        fn check_pending_changes(this, input: &GitPendingChangesInput) -> GitPendingChangesResult
            = git::CheckPendingChanges { input: input.clone() };
    }

    fn replace_automations_for_column(
        &self,
        swimlane_id: &str,
        automations: &[AutomationWriteInput],
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.ask_done(automations::ReplaceForColumn {
            swimlane_id: swimlane_id.to_owned(),
            rows: automations.to_vec(),
            project_id: owned(project_id),
        })
    }

    fn on_bulk_delete_progress(&self, listener: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        let id = self.last_listener.get() + 1;
        self.last_listener.set(id);
        self.hear_progress.borrow_mut().push((id, listener.into()));
        let listeners = Rc::clone(&self.hear_progress);
        Subscription::new(move || listeners.borrow_mut().retain(|(known, _)| *known != id))
    }

    fn track_feature_used(&self, feature: &'static str) {
        drop(self.ask(analytics::TrackFeatureUsed {
            feature: feature.to_owned(),
        }));
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        let Some(page) = self.page() else {
            return Box::pin(ready(false));
        };
        let opened = page.projects.open_project(project_id);
        Box::pin(async move { opened.await == OpenProjectOutcome::Opened })
    }

    fn invalidate_project(&self, project_id: &str) {
        if let Some(page) = self.page() {
            page.configs.project_cache().invalidate(project_id);
        }
    }

    fn is_first_run_over(&self) -> bool {
        self.page()
            .is_some_and(|page| page.configs.get().config.has_completed_first_run)
    }

    fn end_first_run(&self) {
        if let Some(page) = self.page() {
            let patch = [("hasCompletedFirstRun".to_owned(), Value::Bool(true))];
            drop(
                page.configs
                    .update_config(ConfigPatch(patch.into_iter().collect())),
            );
        }
    }

    /// The names an icon has are in the page itself, so the board never waits for them.
    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        if let Some(page) = self.page() {
            page.session_replica.set_spawn_progress(task_id, label);
        }
    }

    fn set_pending_command_label(&self, task_id: &str, label: &str) {
        if let Some(page) = self.page() {
            page.session_replica.set_pending_command_label(task_id, label);
        }
    }

    fn clear_pending_command_label(&self, task_id: &str) {
        if let Some(page) = self.page() {
            page.session_replica.clear_pending_command_label(task_id);
        }
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        let Some(page) = self.page() else {
            return Box::pin(ready(()));
        };
        let synced = page.session_replica.sync_sessions();
        Box::pin(async move { _ = synced.await })
    }

    fn refused_board_move(
        &self,
        task: &Task,
        target_swimlane_id: &str,
        swimlanes: &[Shared<Swimlane>],
    ) -> Option<String> {
        let stores = self.stores()?;
        let swimlanes: Vec<Swimlane> = swimlanes.iter().map(|lane| (**lane).clone()).collect();
        refused_board_move(task, target_swimlane_id, &swimlanes, &*stores)
    }

    fn refuse_restore_if_locked(&self, task: &Task, target: Option<&Swimlane>) -> bool {
        let (Some(stores), Some(page)) = (self.stores(), self.page()) else {
            return false;
        };
        refuse_restore_if_locked(task, target, &stores, &page)
    }

    fn is_workflow_lock_message(&self, message: &str, task: &Task) -> bool {
        let workflow = self
            .stores()
            .and_then(|stores| board_workflow_now(task, &*stores));
        is_workflow_lock_message(message, task.display_id, workflow.as_ref())
    }

    fn show_workflow_refusal(&self, task: &Task, refusal: &str) {
        if let (Some(stores), Some(page)) = (self.stores(), self.page()) {
            show_workflow_refusal(task, refusal.to_owned(), &stores, &page);
        }
    }
}

fn root_classes() -> Option<web_sys::DomTokenList> {
    Some(page::document()?.document_element()?.class_list())
}

impl ConfigWindow for AppWindow {
    asks! {
        fn config(this) -> AppConfig = config::Get { project_id: None };
        fn global_config(this) -> AppConfig = config::GetGlobal {};
        fn set_config(this, patch: &ConfigPatch) -> ConfigSetResult = config::Set { config: patch.clone() };
        fn project_overrides(this, path: &str) -> Option<ConfigPatch>
            = config::GetProjectOverridesByPath { project_path: path.to_owned() };
        fn set_project_overrides(this, path: &str, overrides: &ConfigPatch) -> ConfigSetResult
            = config::SetProjectOverridesByPath { project_path: path.to_owned(), overrides: overrides.clone() };
        fn save_design_guide(this, edit: &DesignGuideEdit) -> ConfigSetResult
            = local_artifacts::SaveDesignGuide { edit: edit.clone() };
        fn app_version(this) -> String = app::GetVersion {};
        fn detect_git(this, force_refresh: Option<bool>) -> GitDetectResult = git::Detect { force_refresh };
        fn agents(this, force_refresh: Option<bool>) -> Vec<AgentDetectionInfo>
            = agents::List { force_refresh, project_path: None };
    }

    fn set_config_now(&self, patch: &ConfigPatch) {
        drop(self.ask(config::SetSync {
            config: patch.clone(),
        }));
    }

    fn leave_settings_field(&self) {
        let focused = page::focused();
        let field =
            focused.filter(|field| matches!(field.closest("[data-testid=\"settings-panel\"]"), Ok(Some(_))));
        if let Some(field) = field
            .as_ref()
            .and_then(|field| field.dyn_ref::<web_sys::HtmlElement>())
        {
            // Fails only for an element that is gone.
            let _ = field.blur();
        }
    }

    fn remember_theme(&self, theme: &OrUnknown<ThemeMode>) {
        let storage = page::window().and_then(|window| window.local_storage().ok().flatten());
        if let Some(storage) = storage {
            // A full or closed store costs one flash of the other theme at the next start.
            let _ = storage.set_item(THEME_KEY, theme.as_str());
        }
    }

    fn paint_theme(&self, theme: &OrUnknown<ThemeMode>) {
        let Some(classes) = root_classes() else { return };
        let all = (0..classes.length()).filter_map(|place| classes.item(place));
        let old: Vec<String> = all.filter(|name| name.starts_with("theme-")).collect();
        for name in old {
            // Fails only for a name with a space in it.
            let _ = classes.remove_1(&name);
        }
        if theme.known() != Some(ThemeMode::Dark) {
            let _ = classes.add_1(&format!("theme-{}", theme.as_str()));
        }
    }

    fn turn_motion(&self, on: bool) {
        if let Some(classes) = root_classes() {
            let _ = classes.toggle_with_force("no-motion", !on);
        }
    }
}

impl SessionReplicaWindow for AppWindow {
    asks! {
        fn list_sessions(this) -> Vec<Session> = sessions::List {};
        fn session_usage(this, project_id: Option<&str>) -> IndexMap<String, SessionUsage>
            = sessions::GetUsage { project_id: owned(project_id) };
        fn session_activity(this) -> IndexMap<String, ActivityState> = sessions::GetActivity { project_id: None };
        fn session_activity_reasons(this) -> IndexMap<String, ActivityReason>
            = sessions::GetActivityReasons { project_id: None };
        fn session_events(this, project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>>
            = sessions::GetEventsCache { project_id: owned(project_id) };
        fn session_first_output(this) -> IndexMap<String, bool> = sessions::GetFirstOutput {};
        fn spawn_progress(this) -> IndexMap<String, String> = tasks::GetSpawnProgress {};
        fn session_message_trails(this) -> IndexMap<String, Vec<AssistantMessageTrailEntry>>
            = sessions::GetMessageTrails {};
        fn session_queue(this) -> QueueSnapshot = sessions::GetQueueSnapshot {};
        fn kill_session(this, id: &str) -> () = sessions::Kill { session_id: id.to_owned() };
        fn reset_session(this, task_id: &str, project_id: Option<&str>) -> ()
            = sessions::Reset { task_id: task_id.to_owned(), project_id: owned(project_id) };
        fn suspend_session(this, task_id: &str, project_id: Option<&str>) -> ()
            = sessions::Suspend { task_id: task_id.to_owned(), project_id: owned(project_id) };
        fn resume_session(this, task_id: &str, prompt: Option<&str>, project_id: Option<&str>) -> Option<Session>
            = sessions::Resume {
                task_id: task_id.to_owned(),
                resume_prompt: owned(prompt),
                project_id: owned(project_id),
            };
        fn resume_session_on_open(this, task_id: &str, project_id: Option<&str>) -> ()
            = sessions::ResumeOnOpen { task_id: task_id.to_owned(), project_id: owned(project_id) };
        fn live_session(this, task_id: &str, project_id: Option<&str>) -> Option<Session>
            = sessions::Reconcile { task_id: task_id.to_owned(), project_id: owned(project_id) };
    }

    fn spawn_session(&self, input: &Value, project_id: Option<&str>) -> Answer<Session> {
        let project_id = owned(project_id);
        self.ask_with(input.clone(), |input| sessions::Spawn { input, project_id })
    }

    fn report_sync_failure(&self, fetch: &'static str, error: &CaughtError) {
        tracing::warn!(fetch, name = ?error.name, "the sessions could not be read");
    }

    /// See [`SessionWindow::claim_arrival_focus`].
    fn claim_terminal_focus(&self, _: Option<&str>) {}
}

impl ProjectWindow for AppWindow {
    asks! {
        fn list_projects(this) -> Vec<Project> = projects::List {};
        fn create_project(this, input: &ProjectCreateInput) -> Project = projects::Create { input: input.clone() };
        fn delete_project(this, id: &str) -> ProjectDeleteResult = projects::Delete { id: id.to_owned() };
        fn open_project(this, id: &str) -> () = projects::Open { id: id.to_owned() };
        fn open_project_row(this) -> Option<Project> = projects::GetCurrent {};
        fn open_project_by_path(this, path: &str, overrides: Option<&ProjectOpenByPathOverrides>) -> Project
            = projects::OpenByPath { path: path.to_owned(), overrides: overrides.cloned() };
        fn probe_project_path(this, path: &str) -> ProjectPathProbe = projects::ProbePath { path: path.to_owned() };
        fn ensure_git(this, path: &str) -> ProjectEnsureGitResult = projects::EnsureGit { path: path.to_owned() };
        fn reorder_projects(this, ids: &[String]) -> () = projects::Reorder { ids: ids.to_vec() };
        fn rename_project(this, id: &str, name: &str) -> Project
            = projects::Rename { id: id.to_owned(), name: name.to_owned() };
        fn relocate_project(this, id: &str, path: &str, options: Option<ProjectRelocateOptions>)
            -> ProjectRelocateResult
            = projects::Relocate { id: id.to_owned(), new_path: path.to_owned(), options };
        fn set_project_group(this, id: &str, group_id: Option<&str>) -> ()
            = projects::SetGroup { project_id: id.to_owned(), group_id: owned(group_id) };
        fn paused_tasks(this) -> PausedTasksByProject = projects::PausedTasks {};
        fn list_groups(this) -> Vec<ProjectGroup> = project_groups::List {};
        fn create_group(this, input: &ProjectGroupCreateInput) -> ProjectGroup
            = project_groups::Create { input: input.clone() };
        fn update_group(this, id: &str, name: &str) -> ProjectGroup
            = project_groups::Update { id: id.to_owned(), name: name.to_owned() };
        fn delete_group(this, id: &str) -> () = project_groups::Delete { id: id.to_owned() };
        fn reorder_groups(this, ids: &[String]) -> () = project_groups::Reorder { ids: ids.to_vec() };
        fn set_group_collapsed(this, id: &str, collapsed: bool) -> ()
            = project_groups::SetCollapsed { id: id.to_owned(), collapsed };
    }

    fn set_project_agent(&self, id: &str, agent: &str) -> Answer<Option<Project>> {
        some_project(self.ask(projects::SetDefaultAgent {
            id: id.to_owned(),
            agent_name: agent.to_owned(),
        }))
    }

    fn set_project_model(&self, id: &str, model: Option<&str>) -> Answer<Option<Project>> {
        some_project(self.ask(projects::SetDefaultModel {
            id: id.to_owned(),
            model: owned(model),
        }))
    }

    fn set_project_effort(&self, id: &str, effort: Option<&str>) -> Answer<Option<Project>> {
        some_project(self.ask(projects::SetDefaultEffort {
            id: id.to_owned(),
            effort: owned(effort),
        }))
    }
}

impl AddProjectWindow for AppWindow {
    asks! {
        fn select_folder(this, options: &SelectFolderOptions) -> Option<String>
            = dialog::SelectFolder { options: Some(options.clone()) };
        fn probe_path(this, path: &str) -> ProjectPathProbe = projects::ProbePath { path: path.to_owned() };
        fn ensure_git(this, path: &str) -> ProjectEnsureGitResult = projects::EnsureGit { path: path.to_owned() };
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        let opened = BoardWindow::open_project(self, project_id);
        Box::pin(async move { _ = opened.await })
    }

    fn open_project_by_path(&self, path: &str, name: &str) -> Answer<bool> {
        let Some(page) = self.page() else {
            return Box::pin(ready(Ok(false)));
        };
        let overrides = ProjectOpenByPathOverrides {
            name: Some(name.to_owned()),
            ..ProjectOpenByPathOverrides::default()
        };
        let opened = page.projects.open_project_by_path(path, Some(overrides));
        Box::pin(async move { opened.await.map(|project| project.is_some()) })
    }
}

impl SshWindow for AppWindow {
    asks! {
        fn detect_ssh_client(this, options: Option<SshDetectClientOptions>) -> SshClientStatus
            = ssh::DetectClient { options };
        fn list_ssh_hosts(this) -> Vec<SshHostStatus> = ssh::ListHosts {};
        fn probe_host_key(this, destination: &str) -> SshHostKeyProbe
            = ssh::ProbeHostKey { destination: destination.to_owned() };
        fn list_ssh_config_hosts(this) -> Vec<SshConfigHost> = ssh::ListConfigHosts {};
        fn add_ssh_host(this, input: &SshHostAddInput) -> SshHostStatus = ssh::AddHost { input: input.clone() };
        fn remove_ssh_host(this, host_id: &str) -> () = ssh::RemoveHost { host_id: host_id.to_owned() };
        fn clear_ssh_host_data(this, host_id: &str) -> SshClearHostDataResult
            = ssh::ClearHostData { host_id: host_id.to_owned() };
        fn update_ssh_host(this, host_id: &str, input: &SshHostUpdateInput) -> SshHostStatus
            = ssh::UpdateHost { host_id: host_id.to_owned(), input: input.clone() };
        fn reconnect_ssh_host(this, host_id: &str) -> SshHostStatus
            = ssh::ReconnectHost { host_id: host_id.to_owned() };
        fn ssh_host_program(this, host_id: &str) -> SshHostProgram
            = ssh::HostProgram { host_id: host_id.to_owned() };
        fn check_key_file(this, path: &str) -> () = ssh::CheckKeyFile { key_file_path: path.to_owned() };
        fn probe_changed_key(this, host_id: &str) -> SshHostKeyProbe
            = ssh::ProbeChangedKey { host_id: host_id.to_owned() };
        fn trust_new_key(this, host_id: &str, shown_fingerprint: &str) -> SshHostStatus = ssh::TrustNewKey {
            host_id: host_id.to_owned(),
            shown_fingerprint: shown_fingerprint.to_owned(),
        };
        fn probe_remote_folder(this, host_id: &str, path: &str) -> SshRemoteFolderProbe
            = ssh::ProbeRemoteFolder { host_id: host_id.to_owned(), folder_path: path.to_owned() };
        fn list_remote_directories(this, host_id: &str, path: &str) -> SshDirectoryListing
            = ssh::ListDirectories { host_id: host_id.to_owned(), directory_path: path.to_owned() };
    }
}

impl BacklogWindow for AppWindow {
    asks! {
        fn list_backlog(this) -> Vec<BacklogTask> = backlog::List {};
        fn create_backlog_task(this, input: &BacklogTaskCreateInput) -> BacklogTask
            = backlog::Create { input: input.clone() };
        fn update_backlog_task(this, input: &BacklogTaskUpdateInput) -> BacklogTask
            = backlog::Update { input: input.clone() };
        fn delete_backlog_task(this, id: &str) -> () = backlog::Delete { id: id.to_owned() };
        fn reorder_backlog(this, ids: &[String], moved_id: Option<&str>) -> ()
            = backlog::Reorder { ids: ids.to_vec(), moved_id: owned(moved_id) };
        fn delete_backlog_tasks(this, ids: &[String]) -> () = backlog::BulkDelete { ids: ids.to_vec() };
        fn promote_backlog_tasks(this, input: &BacklogPromoteInput) -> Vec<Task>
            = backlog::Promote { input: input.clone() };
        fn demote_task(this, input: &BacklogDemoteInput, project_id: Option<&str>) -> BacklogTask
            = backlog::Demote { input: input.clone(), project_id: owned(project_id) };
        fn rename_label(this, old_name: &str, new_name: &str) -> Number
            = backlog::RenameLabel { old_name: old_name.to_owned(), new_name: new_name.to_owned() };
        fn delete_label(this, name: &str) -> Number = backlog::DeleteLabel { name: name.to_owned() };
    }
}

impl PrSignInWindow for AppWindow {
    fn missing_pr_sign_ins(&self, pr_urls: &[String]) -> Answer<IndexMap<String, Option<String>>> {
        let pr_urls = pr_urls.to_vec();
        let answer = self.ask(git::PrSignInsMissing { pr_urls });
        Box::pin(async move {
            let missing = answer.await?;
            Ok(missing.into_iter().map(|(url, name)| (url, Some(name))).collect())
        })
    }
}

impl IdWindow for AppWindow {
    fn new_id(&self) -> String {
        let crypto = page::window().and_then(|window| window.crypto().ok());
        crypto.map(|crypto| crypto.random_uuid()).unwrap_or_default()
    }
}

impl WorkflowWindow for AppWindow {
    asks! {
        fn list_workflows(this, project_id: &str) -> Vec<WorkflowSummary>
            = workflows::List { project_id: project_id.to_owned() };
        fn list_all_workflows(this) -> Vec<WorkflowListEntry> = workflows::ListAll {};
        fn list_supersessions(this, project_id: &str) -> Vec<WorkflowSupersession>
            = workflows::ListSupersessions { project_id: project_id.to_owned() };
        fn workflow_detail(this, project_id: &str, workflow_id: &str) -> WorkflowDetail
            = workflows::Get { project_id: project_id.to_owned(), workflow_id: workflow_id.to_owned() };
        fn create_workflow(this, project_id: &str, source_task_id: Option<&str>) -> Workflow
            = workflows::Create { project_id: project_id.to_owned(), source_task_id: owned(source_task_id) };
        fn rename_workflow(this, project_id: &str, workflow_id: &str, title: &str) -> Workflow
            = workflows::Rename {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                title: title.to_owned(),
            };
        fn delete_workflow(this, project_id: &str, workflow_id: &str, options: Option<&WorkflowDeleteOptions>)
            -> WorkflowDeleteReport
            = workflows::Delete {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                options: options.cloned(),
            };
        fn start_workflow(this, project_id: &str, workflow_id: &str, reset_task_ids: &[String])
            -> WorkflowStartReport
            = workflows::Start {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                reset_task_ids: reset_task_ids.to_vec(),
            };
        fn pause_workflow(this, project_id: &str, workflow_id: &str) -> WorkflowPauseReport
            = workflows::Pause { project_id: project_id.to_owned(), workflow_id: workflow_id.to_owned() };
        fn resume_workflow(this, project_id: &str, workflow_id: &str) -> WorkflowResumeReport
            = workflows::Resume { project_id: project_id.to_owned(), workflow_id: workflow_id.to_owned() };
        fn add_workflow_task(this, project_id: &str, workflow_id: &str, input: &WorkflowTaskInput) -> String
            = workflows::AddTask {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                input: input.clone(),
            };
        fn remove_workflow_task(this, project_id: &str, workflow_id: &str, key: &str) -> ()
            = workflows::RemoveTask {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                key: key.to_owned(),
            };
        fn set_workflow_link(
            this,
            project_id: &str,
            workflow_id: &str,
            blocker_key: &str,
            blocked_key: &str,
            linked: bool
        ) -> () = workflows::SetLink {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            blocker_key: blocker_key.to_owned(),
            blocked_key: blocked_key.to_owned(),
            linked,
        };
        fn list_join_candidates(this, project_id: &str, workflow_id: &str, board_project_id: &str)
            -> Vec<WorkflowJoinCandidate>
            = workflows::ListJoinCandidates {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                board_project_id: board_project_id.to_owned(),
            };
        fn add_card_blocker(this, project_id: &str, workflow_id: &str, blocked_key: &str, card: &BlockerCard) -> ()
            = workflows::AddCardBlocker {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                blocked_key: blocked_key.to_owned(),
                card_project_id: card.project_id.clone(),
                card_task_id: card.task_id.clone(),
            };
        fn set_workflow_route(this, project_id: &str, workflow_id: &str, key: &str, swimlane_ids: &[String]) -> ()
            = workflows::SetRoute {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                key: key.to_owned(),
                swimlane_ids: swimlane_ids.to_vec(),
            };
        fn set_workflow_wait(this, project_id: &str, workflow_id: &str, key: &str, swimlane_ids: &[String]) -> ()
            = workflows::SetWait {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                key: key.to_owned(),
                swimlane_ids: swimlane_ids.to_vec(),
            };
        fn set_task_plan_approval(
            this,
            project_id: &str,
            workflow_id: &str,
            key: &str,
            plan_approval: Option<PlanApproval>
        ) -> () = workflows::SetTaskPlanApproval {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            key: key.to_owned(),
            plan_approval,
        };
        fn set_workflow_positions(
            this,
            project_id: &str,
            workflow_id: &str,
            positions: Option<&[WorkflowCanvasPosition]>
        ) -> () = workflows::SetPositions {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            positions: positions.map(<[_]>::to_vec),
        };
        fn pause_workflow_agent(this, project_id: &str, workflow_id: &str) -> ()
            = workflows::AgentPause { project_id: project_id.to_owned(), workflow_id: workflow_id.to_owned() };
    }

    fn update_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        edit: &WorkflowTaskEdit,
    ) -> Answer<()> {
        let (project_id, workflow_id) = (project_id.to_owned(), workflow_id.to_owned());
        let key = key.to_owned();
        self.ask_with(Value::Object(edit.clone()), |input| workflows::UpdateTask {
            project_id,
            workflow_id,
            key,
            input,
        })
    }

    fn open_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        let (cols, rows) = cols_and_rows(grid);
        self.ask(workflows::AgentOpen {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            cols,
            rows,
        })
    }

    fn resume_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        let (cols, rows) = cols_and_rows(grid);
        self.ask(workflows::AgentResume {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            cols,
            rows,
        })
    }
}

impl WorkflowsPageWindow for AppWindow {
    /// The page itself is not here yet, so no window is open over it.
    fn close_workflow_windows(&self) {}

    /// Nothing opens that window yet.
    fn focus_workflows_pop_out(&self) -> Answer<()> {
        Box::pin(ready(Ok(())))
    }
}

impl PopOutWindow for AppWindow {
    asks! {
        fn open_pop_outs(this) -> Vec<String> = pop_out::ListOpen {};
    }
}

impl UpdaterWindow for AppWindow {
    asks! {
        fn update_status(this) -> UpdateStatus = updater::GetStatus {};
        fn release_history(this) -> ReleaseHistoryResult = updater::GetReleaseHistory {};
        fn check_for_update(this) -> ()
            = updater::CheckForUpdate { reason: UpdaterCheckForUpdateReason::Manual };
        fn install_update(this) -> () = updater::InstallUpdate {};
        fn cancel_install(this) -> () = updater::CancelInstall {};
    }
}

impl LeftoverProcessesWindow for AppWindow {
    asks! {
        fn stop_leftover_process(this, id: &str) -> LeftoverStopOutcome
            = leftover_processes::Stop { process_id: id.to_owned() };
        fn check_leftover_processes(this, ids: &[String]) -> Vec<String>
            = leftover_processes::Check { process_ids: ids.to_vec() };
    }
}

impl BranchSource for AppWindow {
    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(self)
    }

    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        self.ask(git::ListBranches {
            project_id: owned(project_id),
        })
    }
}

impl BaseRefWindow for AppWindow {
    asks! {
        fn resolve_ref(this, reference: &str, project_id: Option<&str>, fetch_tag: bool) -> GitResolveRefResult
            = git::ResolveRef {
                r#ref: reference.to_owned(),
                project_id: owned(project_id),
                options: Some(GitResolveRefOptions { fetch_tag: Some(fetch_tag) }),
            };
    }
}

impl ProjectPaths for AppWindow {
    fn probe_path(&self, path: &str) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        AddProjectWindow::probe_path(self, path)
    }
}
