//! An app in which nothing happens: no project, no session, and a core that finds nothing.

use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_kit::link::{Core, FakeCore};
use kangentic_ui_pop_out::app::{
    AppScreens, AppStores, BrowserPane, ChangesPanel, DiffViewer, DrawTrigger, PopOutApp,
    PopOutParts, Pushes, TaskChanges, TaskWindowLayer, TaskWindows,
};
use kangentic_ui_pop_out::page::BrowserPage;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::open::{ArtifactNotesDraft, DiffContent};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Board, Ids, Sessions, Shared, Store, Subscription};
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_window_api::messages::{git, monitor, pop_out, projects, window};
use kangentic_window_api::window_start::WindowStart;
use serde_json::Value;
use wasm_bindgen::JsCast as _;

/// Which windows of their own are open: the button for one turns into the button that brings it to the front.
static OPEN: GlobalSignal<Ids> =
    Signal::global(|| Shared::new(IndexSet::from(["knowledge-graph".to_owned()])));

struct Quiet {
    screens: Screens,
}

fn failed<T: 'static>() -> Answer<T> {
    let error = CaughtError {
        message: "nothing answers here".to_owned(),
        ..CaughtError::default()
    };
    Box::pin(ready(Err(error)))
}

/// Functions that do nothing, and ones that fail.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { failed() }
    };
}

/// Components that other crates own.
macro_rules! empty {
    ($(fn $name:ident($($argument:ty),*);)*) => {
        $(fn $name(&self, $(_: $argument),*) -> Element { rsx! {} })*
    };
}

impl Window for Quiet {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        0
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    fn failure_text(&self, error: &CaughtError, _: Option<&str>) -> FailureText {
        FailureText {
            message: error.message.clone(),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }

    quiet! {
        fn add_toast(Toast);
        fn report_failure(&'static str, &'static str, &CaughtError);
    }
}

impl SessionWindow for Quiet {
    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        false
    }

    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        ArtifactNotesDraft {
            notes: Vec::new(),
            pending: None,
        }
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    quiet! {
        fn spawn_transient(SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult>;
        fn kill_transient(&str, bool) -> Answer<()>;
        fn set_transient_branch(&str, &str) -> Answer<()>;
        fn inject_settings(SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult>;
        fn start_shell(&str, &ShellPaneOwner) -> Answer<Session>;
        fn worktree_head(&str) -> Answer<GitWorktreeHeadResult>;
        fn save_detail_view_state(&str, &TaskDetailViewState, Option<&str>) -> Answer<()>;
        fn crashed_surfaces() -> Answer<IndexMap<String, BrowserCrashKind>>;
        fn offscreen_surfaces() -> Answer<Vec<BrowserOffscreenSurface>>;
        fn upsert_session(&Shared<Session>);
        fn claim_arrival_focus(&str);
        fn clear_timer(u64);
    }
}

impl BoardWindow for Quiet {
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

    quiet! {
        fn list_tasks() -> Answer<Vec<Task>>;
        fn list_archived_tasks() -> Answer<Vec<Task>>;
        fn list_archived_preview(u32) -> Answer<BoardArchivedPreview>;
        fn create_task(&TaskCreateInput, Option<&str>) -> Answer<Task>;
        fn update_task(&TaskUpdateInput, Option<&str>) -> Answer<Task>;
        fn delete_task(&str, Option<&str>) -> Answer<()>;
        fn move_task(&TaskMoveInput, Option<&str>) -> Answer<()>;
        fn set_runtime_override(&TaskSetRuntimeOverrideInput, Option<&str>) -> Answer<TaskSetRuntimeOverrideResult>;
        fn unarchive_task(&TaskUnarchiveInput, Option<&str>) -> Answer<Task>;
        fn bulk_delete_tasks(&[String], Option<&str>) -> Answer<TaskBulkDeleteResult>;
        fn bulk_unarchive_tasks(&[String], &str, Option<&str>) -> Answer<()>;
        fn list_swimlanes() -> Answer<Vec<Swimlane>>;
        fn create_swimlane(&SwimlaneCreateInput, Option<&str>) -> Answer<Swimlane>;
        fn update_swimlane(&SwimlaneUpdateInput, Option<&str>) -> Answer<Swimlane>;
        fn delete_swimlane(&str, Option<&str>) -> Answer<()>;
        fn reorder_swimlanes(&[String], Option<&str>) -> Answer<()>;
        fn list_automations(Option<&str>) -> Answer<Vec<ColumnAutomation>>;
        fn replace_automations_for_column(&str, &[AutomationWriteInput], Option<&str>) -> Answer<()>;
        fn run_automation_again(&str, &str, Option<&str>) -> Answer<AutomationRunAgainResult>;
        fn board_profiles(Option<&str>) -> Answer<Vec<BoardProfile>>;
        fn set_board_profiles(&[BoardProfile], Option<&str>) -> Answer<()>;
        fn shortcuts() -> Answer<Vec<BoardConfigGetShortcutsResultItem>>;
        fn last_config_warnings(&str) -> Answer<Vec<String>>;
        fn apply_board_config(&str) -> Answer<Vec<String>>;
        fn check_pending_changes(&GitPendingChangesInput) -> Answer<GitPendingChangesResult>;
        fn track_feature_used(&'static str);
        fn invalidate_project(&str);
        fn end_first_run();
        fn set_spawn_progress(&str, Option<&str>);
        fn set_pending_command_label(&str, &str);
        fn clear_pending_command_label(&str);
        fn show_workflow_refusal(&Task, &str);
    }
}

impl AppStores for Quiet {
    fn load_current_project(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn load_config(&self) -> Answer<()> {
        Box::pin(ready(Ok(())))
    }

    fn current_project_path(&self) -> Option<String> {
        None
    }

    fn config(&self) -> Shared<AppConfig> {
        Shared::default()
    }

    fn is_config_loaded(&self) -> bool {
        true
    }

    fn on_config_change(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn open_pop_outs(&self) -> Ids {
        OPEN()
    }

    /// No session is there, and that is the last word.
    fn sync_sessions(&self) -> Answer<bool> {
        Box::pin(ready(Ok(true)))
    }

    fn enqueue_session_update(&self, update: Box<dyn FnOnce()>) {
        update();
    }

    fn is_workflow_watched(&self, _: &str) -> bool {
        false
    }

    fn has_watched_workflows(&self) -> bool {
        false
    }

    quiet! {
        fn load_projects();
        fn set_current_project(Project);
        fn load_agent_list() -> Answer<()>;
        fn set_diff_view_mode(AppConfigDiffViewMode);
        fn set_open_pop_outs(Vec<String>);
        fn sync_queue_snapshot();
        fn remove_session(&str);
        fn mark_session_exited(&str, Number);
        fn mark_first_output(&str);
        fn update_activity(&str, ActivityState, ActivityReason);
        fn update_message_trail(&str, Vec<AssistantMessageTrailEntry>);
        fn set_queue_snapshot(QueueSnapshot);
        fn set_spawn_progress(&str, Option<&str>);
        fn enqueue_usage(&str, SessionUsage);
        fn enqueue_event(&str, SessionEvent);
        fn open_monitor();
        fn hydrate_monitor_view(&MonitorView);
        fn apply_monitor_activity(&str, ActivityState, ActivityReason);
        fn apply_monitor_snapshot(MonitorSnapshot);
        fn load_monitor_snapshot();
        fn open_knowledge_graph();
        fn close_knowledge_graph();
        fn open_usage_dashboard();
        fn load_all_workflows();
        fn load_watched_workflows();
        fn handle_workflow_changed(&WorkflowChangedEvent);
        fn open_workflows_page();
        fn open_workflow(&str, &str);
        fn apply_publish_ended(&ArtifactPublishEndedEvent);
        fn apply_build_ended(&ArtifactBuildEndedEvent);
        fn load_known_artifact_tasks();
        fn show_design_guide_toast(&DesignGuideChangedEvent);
        fn handle_artifacts_changed(&LocalArtifactsChangedEvent);
    }
}

impl TaskWindows for Quiet {
    fn command_terminal_slots(&self) -> Vec<String> {
        Vec::new()
    }

    fn has_task_window(&self) -> bool {
        false
    }

    fn task_anchor(&self, project_id: &str, task_id: &str) -> String {
        format!("{project_id}:{task_id}")
    }

    fn is_anchor_open(&self, _: &str) -> bool {
        false
    }

    fn open_task_window(&self, _: &str, _: &str) -> String {
        String::new()
    }

    fn first_task_window(&self) -> Option<String> {
        None
    }

    quiet! {
        fn maximize_task_window(&str);
        fn request_window_close(&str);
        fn use_task_pop_out_sync();
        fn use_monitor_detail_ownership();
        fn use_workflows_detail_ownership();
        fn use_close_command_window_on_removal();
    }
}

impl AppScreens for Quiet {
    fn tooltip(&self, _: String, draw: DrawTrigger) -> Element {
        draw(Vec::new())
    }

    fn error_boundary(&self, children: Element) -> Element {
        children
    }

    fn panel_error_boundary(&self, _: &'static str, _: String, children: Element) -> Element {
        children
    }

    fn completed_changes_entity_id(&self, task_id: &str) -> String {
        task_id.to_owned()
    }

    fn use_task_changes(&self, _: &str, _: &str) -> TaskChanges {
        TaskChanges::default()
    }

    fn diff_content_from_seed(&self, _: &Value, _: &str) -> Option<DiffContent> {
        None
    }

    fn is_same_diff_content(&self, first: &DiffContent, second: &DiffContent) -> bool {
        first == second
    }

    empty! {
        fn centered_spinner(Option<&'static str>, Option<&'static str>);
        fn toast_container(u32);
        fn window_dictation();
        fn stats_dashboard();
        fn shell_pane(String);
        fn browser_pane(BrowserPane);
        fn monitor();
        fn monitor_detail_layer(&'static str);
        fn knowledge_graph();
        fn knowledge_graph_detail_layer(&'static str, &'static str);
        fn workflows_page_body();
        fn workflows_detail_layer(&'static str);
        fn command_terminal_layer(Callback);
        fn command_terminal_browser_bridge(String);
        fn command_terminal_browser_host(String);
        fn task_window_layer(TaskWindowLayer);
        fn changes_panel(ChangesPanel);
        fn completed_changes_empty(GitTaskChangesEmptyReason);
        fn diff_viewer(DiffViewer);
        fn warm_diff(&'static str, &'static str, Callback);
    }

    quiet! {
        fn fetch_diff_content(GitFileContentInput, bool, Option<Shared<DiffContent>>) -> Answer<DiffContent>;
        fn open_changes_file_window(PopOutChangesFileParams);
    }
}

impl Pushes for Quiet {
    fn hear(&self, _: &'static str, _: Box<dyn Fn(Value)>) -> Subscription {
        Subscription::new(|| {})
    }
}

impl Clock for Quiet {
    fn now(&self) -> i64 {
        0
    }
}

impl Timers for Quiet {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        0
    }

    fn clear_timeout(&self, _: TimerId) {}
}

/// What `escape_owned_elsewhere` of `ui-utils-board` asks, straight from the page. That crate's `Page` has no
/// real one yet.
fn is_escape_owned_elsewhere(event: &web_sys::KeyboardEvent) -> bool {
    let document = web_sys::window().and_then(|window| window.document());
    let active = document
        .as_ref()
        .and_then(web_sys::Document::active_element);
    let active = active.and_then(|active| active.dyn_into::<web_sys::HtmlElement>().ok());
    let is_typing = active.is_some_and(|active| {
        matches!(active.tag_name().as_str(), "INPUT" | "TEXTAREA") || active.is_content_editable()
    });
    let layer =
        document.and_then(|document| document.query_selector("[data-dismissable-layer]").ok()?);
    let target = event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok());
    let own_view = target.and_then(|target| target.closest(".xterm, .find-widget").ok()?);
    event.default_prevented() || is_typing || layer.is_some() || own_view.is_some()
}

/// Shows what the core was asked, so that a person or a script can look at it.
fn write_down(name: &str) {
    let page = web_sys::window().and_then(|window| window.document()?.document_element());
    if let Some(page) = page {
        let asked = page.get_attribute("data-asked").unwrap_or_default();
        let _ = page.set_attribute("data-asked", format!("{asked} {name}").trim());
    }
}

fn core() -> Core {
    let core = FakeCore::default();
    core.answer(|_: monitor::GetTaskDetail| Ok(None));
    core.answer(|_: projects::List| Ok(Vec::new()));
    core.answer(|_: pop_out::AwaitAdoption| Ok(None));
    core.answer(|_: git::DiffFiles| {
        Ok(GitDiffFilesResult {
            files: Vec::new(),
            total_insertions: 0.into(),
            total_deletions: 0.into(),
        })
    });
    core.answer(|_: window::Close| {
        write_down("close");
        Ok(())
    });
    core.answer(|_: window::Minimize| {
        write_down("minimize");
        Ok(())
    });
    core.answer(|_: window::Maximize| {
        write_down("maximize");
        Ok(())
    });
    core.answer(|ask: pop_out::Open| {
        write_down(&format!("open:{}", ask.descriptor.kind().as_str()));
        Ok(true)
    });
    core.answer(|ask: pop_out::Focus| {
        write_down(&format!("focus:{}", ask.descriptor.kind().as_str()));
        Ok(true)
    });
    Core::new(core)
}

pub fn quiet_app() -> PopOutApp {
    let quiet = Rc::new(Quiet {
        screens: Screens::here(),
    });
    let sessions = Store::default();
    let trace = Rc::new(TerminalTrace::new(false, quiet.clone()));
    PopOutApp::new(PopOutParts {
        core: core(),
        sessions: Sessions::new(sessions.clone(), quiet.clone()),
        board: Board::new(Store::default(), sessions, quiet.clone()),
        stores: quiet.clone(),
        windows: quiet.clone(),
        screens: quiet.clone(),
        pushes: quiet.clone(),
        page: Rc::new(BrowserPage::new(
            WindowStart::read::<&str>(&[]),
            is_escape_owned_elsewhere,
        )),
        focused_terminals: Rc::new(FocusedTerminals::new(trace.clone())),
        webgl: WebglAttachments::new(quiet, trace, Rc::new(RendererFailures::new(String::new))),
        is_mac: false,
    })
}
