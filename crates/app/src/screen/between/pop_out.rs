//! What the windows of the system need of the page: its stores, the windows inside it, and the screens they show.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::*;
use kangentic_ui_artifacts::artifacts::artifacts_first_save::handle_artifacts_changed;
use kangentic_ui_artifacts::artifacts::design_guide_toast::show_design_guide_toast;
use kangentic_ui_browser::browser_pane::BrowserPane as BrowserPaneScreen;
use kangentic_ui_changes::diff_error_boundary::DiffErrorBoundary;
use kangentic_ui_changes::{changes_panel, diff_content, diff_viewer, open_file_window};
use kangentic_ui_command_bar::command_terminal_browser::command_terminal_browser_host::{
    CommandTerminalBrowserBridge, CommandTerminalBrowserHost,
};
use kangentic_ui_command_bar::layer::command_terminal_layer::{
    CommandTerminalHost, CommandTerminalLayer, use_close_command_window_on_removal,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::failures::error_boundary::ErrorBoundary;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_common::layout::centered_spinner::CenteredSpinner;
use kangentic_ui_common::page::{ElementRef, mounted, use_element_ref};
use kangentic_ui_conversation::layout::toast_container::ToastContainer;
use kangentic_ui_knowledge_graph::knowledge_graph_detail_layer::KnowledgeGraphDetailLayer;
use kangentic_ui_knowledge_graph::lazy_knowledge_graph::LazyKnowledgeGraph;
use kangentic_ui_pop_out::app::{
    AppScreens, AppStores, BrowserPane, ChangesPanel, DiffViewer, DrawTrigger, TaskChanges,
    TaskWindowLayer, TaskWindows,
};
use kangentic_ui_stats::lazy_stats_dashboard::LazyStatsDashboard;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores_board::open::{ArtifactNotesDraft, DiffContent};
use kangentic_ui_stores_board::screen::show_store;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Ids, Shared, Subscription};
use kangentic_ui_task_detail::completed::completed_changes_empty::CompletedChangesEmpty;
use kangentic_ui_task_detail::completed::completed_changes_tab;
use kangentic_ui_task_detail::completed::use_task_report;
use kangentic_ui_terminal::monitor::lazy_monitor::LazyMonitor;
use kangentic_ui_terminal::monitor::monitor_detail_layer::MonitorDetailLayer;
use kangentic_ui_terminal::monitor::use_monitor_detail_ownership::use_monitor_detail_ownership;
use kangentic_ui_terminal::shell_pane::ShellPane;
use kangentic_ui_window_manager::bridge::use_detail_ownership_sync::{
    DetailOwnership, use_detail_ownership_sync,
};
use kangentic_ui_window_manager::dnd::use_window_resize::{
    DEFAULT_MIN_HEIGHT_PX, DEFAULT_MIN_WIDTH_PX,
};
use kangentic_ui_window_manager::store::geometry::ContainerSize;
use kangentic_ui_window_manager::store::monitor_anchor::{
    monitor_detail_anchor, parse_monitor_anchor,
};
use kangentic_ui_window_manager::store::window_store::{OpenWindow, WindowStoreState};
use kangentic_ui_window_manager::{
    TaskDetailRenderInput, WindowManagerLayer, WindowManagerLayerOptions,
};
use kangentic_ui_workflows::detail::use_workflows_detail_ownership::use_workflows_detail_ownership;
use kangentic_ui_workflows::detail::workflows_detail_layer::WorkflowsDetailLayer;
use kangentic_ui_workflows::list::workflows_page_body::WorkflowsPageBody;
use kangentic_window_api::messages::{config, knowledge_graph};
use serde_json::{Map, Value, json};

use super::changes::WarmDiff;
use super::dictation::WindowDictation;
use super::views::TaskOfWindow;
use crate::screen::app::{App, Links, use_app};

// What a component below reads of a store that has no signal of its own.
pub(in crate::screen) static CONFIG: GlobalSignal<Rc<ConfigState>> = Signal::global(Rc::default);
static PROJECTS: GlobalSignal<Rc<ProjectsState>> = Signal::global(Rc::default);
static OPEN_WINDOWS: GlobalSignal<Rc<PopOutState>> = Signal::global(Rc::default);
static COMMAND_WINDOWS: GlobalSignal<Rc<WindowStoreState>> = Signal::global(Rc::default);
static TASK_WINDOWS: GlobalSignal<Rc<WindowStoreState>> = Signal::global(Rc::default);

/// Follows the stores the components read, for as long as what comes back is kept.
pub fn show_stores(app: &App) -> Vec<Subscription> {
    vec![
        show_store(app.stores.configs.store(), &CONFIG),
        show_store(app.stores.projects.store(), &PROJECTS),
        show_store(app.stores.pop_outs.store(), &OPEN_WINDOWS),
        show_store(app.windows.layers.command.store(), &COMMAND_WINDOWS),
        show_store(app.windows.layers.monitor.store(), &TASK_WINDOWS),
    ]
}

/// Functions that go to the window of the stores as they are.
macro_rules! of_the_stores {
    ($($trait:ident { $(fn $name:ident($($argument:ident: $kind:ty),*) $(-> $answer:ty)?;)* })*) => {
        $(impl $trait for Links {
            $(fn $name(&self, $($argument: $kind),*) $(-> $answer)? {
                $trait::$name(&*self.app().stores.window, $($argument),*)
            })*
        })*
    };
}

of_the_stores! {
    Window {
        fn spawn(work: LocalBoxFuture<'static, ()>);
        fn now() -> i64;
        fn current_project() -> Option<OpenProject>;
        fn add_toast(toast: Toast);
        fn report_failure(area: &'static str, operation: &'static str, error: &CaughtError);
        fn report_failure_with(area: &'static str, operation: &'static str, error: &CaughtError, contexts: HandledErrorContexts);
        fn describe_error(error: &CaughtError) -> String;
        fn failure_text(error: &CaughtError, reason_fallback: Option<&str>) -> FailureText;
        fn as_sentence(reason: &str) -> String;
    }
    SessionWindow {
        fn spawn_transient(input: SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult>;
        fn kill_transient(session_id: &str, respawn: bool) -> Answer<()>;
        fn set_transient_branch(session_id: &str, branch: &str) -> Answer<()>;
        fn inject_settings(input: SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult>;
        fn start_shell(project_id: &str, owner: &ShellPaneOwner) -> Answer<Session>;
        fn worktree_head(path: &str) -> Answer<GitWorktreeHeadResult>;
        fn save_detail_view_state(task_id: &str, state: &TaskDetailViewState, project_id: Option<&str>) -> Answer<()>;
        fn crashed_surfaces() -> Answer<IndexMap<String, BrowserCrashKind>>;
        fn offscreen_surfaces() -> Answer<Vec<BrowserOffscreenSurface>>;
        fn upsert_session(session: &Shared<Session>);
        fn claim_arrival_focus(session_id: &str);
        fn is_task_popped_out(project_id: &str, task_id: &str) -> bool;
        fn read_notes_draft(saved: &Value) -> ArtifactNotesDraft;
        fn set_timer(delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64;
        fn clear_timer(timer: u64);
    }
}

/// The four pushes the original's knowledge graph store hears by itself, until what comes back is dropped.
pub fn follow_knowledge_graph(app: &App) -> Vec<Subscription> {
    let graph = || app.stores.knowledge_graph.clone();
    let (streams, builds, changes, configs) = (graph(), graph(), graph(), graph());
    vec![
        app.windows
            .hear(move |push: knowledge_graph::OnAnswerStream| {
                streams.apply_answer_stream(push.event)
            }),
        app.windows
            .hear(move |push: knowledge_graph::OnGraphBuildProgress| {
                builds.apply_build_progress(&push.project_id, push.progress);
            }),
        app.windows
            .hear(move |push: knowledge_graph::OnGraphChanged| {
                changes.apply_graph_changed(&push.project_id)
            }),
        app.windows
            .hear(move |_: config::OnChanged| configs.apply_config_changed()),
    ]
}

impl AppStores for Links {
    fn load_projects(&self) {
        drop(self.app().stores.projects.load_projects());
    }

    fn load_current_project(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.app().stores.projects.load_current())
    }

    fn set_current_project(&self, project: Project) {
        let project = Shared::new(project);
        self.app()
            .stores
            .projects
            .set(|state| state.current_project = Some(project));
    }

    fn current_project_path(&self) -> Option<String> {
        let projects = PROJECTS.read();
        let project = projects.current_project.as_ref()?;
        Some(project.path.clone())
    }

    fn config(&self) -> Shared<AppConfig> {
        CONFIG.read().config.clone()
    }

    fn is_config_loaded(&self) -> bool {
        CONFIG.read().config_loaded
    }

    fn on_config_change(&self, listener: Box<dyn Fn()>) -> Subscription {
        self.app()
            .stores
            .configs
            .store()
            .subscribe(move |_, _| listener())
    }

    fn load_config(&self) -> Answer<()> {
        Box::pin(self.app().stores.configs.load_config())
    }

    fn load_agent_list(&self) -> Answer<()> {
        Box::pin(self.app().stores.configs.load_agent_list(None))
    }

    fn set_diff_view_mode(&self, mode: AppConfigDiffViewMode) {
        drop(
            self.app()
                .stores
                .configs
                .update_config(ConfigPatch(Map::from_iter([(
                    "diffViewMode".to_owned(),
                    json!(mode),
                )]))),
        );
    }

    fn open_pop_outs(&self) -> Ids {
        OPEN_WINDOWS.read().open_instance_keys.clone()
    }

    fn set_open_pop_outs(&self, keys: Vec<String>) {
        self.app().stores.pop_outs.set(|state| state.set_open(keys));
    }

    fn sync_sessions(&self) -> Answer<bool> {
        let synced = self.app().stores.replica.sync_sessions();
        Box::pin(async move { Ok(synced.await) })
    }

    fn sync_queue_snapshot(&self) {
        drop(self.app().stores.replica.sync_queue_snapshot());
    }

    fn remove_session(&self, session_id: &str) {
        self.app().stores.replica.remove_session(session_id);
    }

    fn mark_session_exited(&self, session_id: &str, exit_code: Number) {
        self.app()
            .stores
            .replica
            .update_session(session_id, |session| {
                session.status = SessionStatus::Exited;
                session.exit_code = Some(exit_code);
            });
    }

    fn mark_first_output(&self, session_id: &str) {
        self.app().stores.replica.mark_first_output(session_id);
    }

    fn update_activity(&self, session_id: &str, state: ActivityState, reason: ActivityReason) {
        self.app()
            .stores
            .replica
            .update_activity(session_id, state, Some(reason));
    }

    fn update_message_trail(&self, session_id: &str, entries: Vec<AssistantMessageTrailEntry>) {
        self.app()
            .stores
            .replica
            .update_message_trail(session_id, entries);
    }

    fn set_queue_snapshot(&self, snapshot: QueueSnapshot) {
        let snapshot = Shared::new(snapshot);
        self.app()
            .stores
            .replica
            .set(|state| state.queue_snapshot = snapshot);
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        self.app().stores.replica.set_spawn_progress(task_id, label);
    }

    /// The original gathers the changes of one moment to draw the page once. Here a page is drawn once anyway.
    fn enqueue_session_update(&self, update: Box<dyn FnOnce()>) {
        update();
    }

    fn enqueue_usage(&self, session_id: &str, usage: SessionUsage) {
        self.app().main.updates.enqueue_usage(session_id, usage);
    }

    fn enqueue_event(&self, session_id: &str, event: SessionEvent) {
        self.app().main.updates.enqueue_event(session_id, event);
    }

    fn open_monitor(&self) {
        self.app().stores.monitor.open();
    }

    fn hydrate_monitor_view(&self, view: &MonitorView) {
        // A view is an object, so it always has fields.
        let saved = serde_json::to_value(view).unwrap_or_default();
        self.app()
            .stores
            .monitor
            .set(|state| state.hydrate_view(saved.as_object()));
    }

    fn apply_monitor_activity(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: ActivityReason,
    ) {
        self.app()
            .stores
            .monitor
            .apply_activity(session_id, state, Some(reason));
    }

    fn apply_monitor_snapshot(&self, snapshot: MonitorSnapshot) {
        self.app().stores.monitor.apply_snapshot(snapshot);
    }

    fn load_monitor_snapshot(&self) {
        drop(self.app().stores.monitor.load_snapshot());
    }

    fn open_knowledge_graph(&self) {
        self.app().stores.knowledge_graph.open(None);
    }

    fn close_knowledge_graph(&self) {
        self.app().stores.knowledge_graph.close();
    }

    fn open_usage_dashboard(&self) {
        self.app().stores.usage_dashboard.open();
    }

    fn load_all_workflows(&self) {
        drop(self.app().stores.workflows.load_all_workflows());
    }

    fn load_watched_workflows(&self) {
        drop(self.app().stores.workflows.load_watched_details());
    }

    fn handle_workflow_changed(&self, event: &WorkflowChangedEvent) {
        self.app().stores.workflows.handle_changed(event);
    }

    fn is_workflow_watched(&self, workflow_id: &str) -> bool {
        let workflows = self.app().stores.workflows.get();
        workflows.watched_details.contains_key(workflow_id)
    }

    fn has_watched_workflows(&self) -> bool {
        !self.app().stores.workflows.get().watched_details.is_empty()
    }

    fn open_workflows_page(&self) {
        self.app().stores.workflows_page.open();
    }

    fn open_workflow(&self, home_project_id: &str, workflow_id: &str) {
        self.app()
            .stores
            .workflows_page
            .open_workflow(home_project_id, workflow_id, None, None);
    }

    fn apply_publish_ended(&self, event: &ArtifactPublishEndedEvent) {
        self.app()
            .stores
            .local_artifacts
            .set(|state| state.apply_publish_ended(event));
    }

    fn apply_build_ended(&self, event: &ArtifactBuildEndedEvent) {
        self.app()
            .stores
            .local_artifacts
            .set(|state| state.apply_build_ended(event));
    }

    fn load_known_artifact_tasks(&self) {
        drop(self.app().stores.local_artifacts.load_known_tasks());
    }

    fn show_design_guide_toast(&self, event: &DesignGuideChangedEvent) {
        show_design_guide_toast(&self.app().artifacts, event.clone());
    }

    fn handle_artifacts_changed(&self, event: &LocalArtifactsChangedEvent) {
        handle_artifacts_changed(&self.app().artifacts, event);
    }
}

impl TaskWindows for Links {
    fn command_terminal_slots(&self) -> Vec<String> {
        let state = COMMAND_WINDOWS.read();
        state
            .windows
            .values()
            .map(|window| window.anchor.clone())
            .collect()
    }

    fn has_task_window(&self) -> bool {
        !TASK_WINDOWS.read().windows.is_empty()
    }

    fn task_anchor(&self, project_id: &str, task_id: &str) -> String {
        monitor_detail_anchor(project_id, task_id)
    }

    fn is_anchor_open(&self, anchor: &str) -> bool {
        let state = self.app().windows.layers.monitor.get();
        state.windows.values().any(|window| window.anchor == anchor)
    }

    fn open_task_window(&self, anchor: &str, title: &str) -> String {
        self.app().windows.layers.monitor.open_window(OpenWindow {
            anchor: anchor.to_owned(),
            title: title.to_owned(),
            skip_enter_animation: true,
            ..OpenWindow::default()
        })
    }

    fn maximize_task_window(&self, window_id: &str) {
        self.app().windows.layers.monitor.maximize_window(window_id);
    }

    fn first_task_window(&self) -> Option<String> {
        self.app()
            .windows
            .layers
            .monitor
            .get()
            .windows
            .keys()
            .next()
            .cloned()
    }

    fn request_window_close(&self, window_id: &str) {
        self.app().windows.layers.closers.request_close(window_id);
    }

    fn use_task_pop_out_sync(&self) {
        let app = &self.app().windows;
        let ownership = DetailOwnership::new(
            app.layers.monitor.clone(),
            TaskDetailHost::TaskPopOut,
            |anchor| {
                let detail = parse_monitor_anchor(anchor)?;
                Some(TaskDetailOwnershipSyncOwnedEntry {
                    project_id: detail.project_id.to_owned(),
                    task_id: detail.task_id.to_owned(),
                })
            },
        );
        use_detail_ownership_sync(app, ownership);
    }

    fn use_monitor_detail_ownership(&self) {
        use_monitor_detail_ownership();
    }

    fn use_workflows_detail_ownership(&self) {
        use_workflows_detail_ownership();
    }

    fn use_close_command_window_on_removal(&self) {
        use_close_command_window_on_removal(&self.app().command);
    }
}

/// The one task that fills a window of the system.
#[component]
fn TaskLayer(layer: TaskWindowLayer) -> Element {
    let manager = use_app().windows.layers.monitor.clone();
    let host = use_element_ref();
    let mut is_there = use_signal(|| false);
    let request_close = layer.request_close;
    let render_task_detail = use_callback(move |input: TaskDetailRenderInput| {
        rsx! {
            for input in [input] {
                TaskOfWindow { key: "{input.window_id}", input, request_close }
            }
        }
    });
    let place = {
        let host: ElementRef = host.clone();
        move |event: MountedEvent| {
            host.set(mounted(&event));
            is_there.set(true);
        }
    };
    rsx! {
        div { class: "absolute inset-0", onmounted: place,
            if is_there() {
                WindowManagerLayer {
                    manager,
                    layer: WindowManagerLayerOptions {
                        min_size: ContainerSize {
                            width: DEFAULT_MIN_WIDTH_PX,
                            height: DEFAULT_MIN_HEIGHT_PX,
                        },
                        should_park_on_close: None,
                        render_task_detail: Some(render_task_detail),
                        reveal_task_detail: None,
                        host_arranged: false,
                        owns_os_window: layer.owns_os_window,
                    },
                    portal_host_id: layer.portal_host_id,
                    portal_host: host.clone(),
                    overlay_test_id: layer.overlay_test_id,
                    overlay_class_name: layer.overlay_class,
                }
            }
        }
    }
}

impl AppScreens for Links {
    fn tooltip(&self, label: String, draw: DrawTrigger) -> Element {
        rsx! {
            Tooltip { label, draw: move |tip: Vec<Attribute>| draw(tip) }
        }
    }

    fn centered_spinner(
        &self,
        class: Option<&'static str>,
        test_id: Option<&'static str>,
    ) -> Element {
        let test_id = test_id.map(str::to_owned);
        rsx! {
            CenteredSpinner { class: class.unwrap_or("h-full"), test_id }
        }
    }

    fn error_boundary(&self, children: Element) -> Element {
        rsx! {
            ErrorBoundary { {children} }
        }
    }

    fn panel_error_boundary(
        &self,
        panel: &'static str,
        message: String,
        children: Element,
    ) -> Element {
        rsx! {
            PanelErrorBoundary { panel, message, {children} }
        }
    }

    fn toast_container(&self, bottom_offset_px: u32) -> Element {
        rsx! {
            ToastContainer { bottom_offset_px }
        }
    }

    fn window_dictation(&self) -> Element {
        rsx! {
            WindowDictation {}
        }
    }

    fn stats_dashboard(&self) -> Element {
        rsx! {
            LazyStatsDashboard {}
        }
    }

    fn shell_pane(&self, session_id: String) -> Element {
        rsx! {
            ShellPane { session_id }
        }
    }

    fn browser_pane(&self, pane: BrowserPane) -> Element {
        rsx! {
            BrowserPaneScreen {
                session_id: pane.session_id,
                task_id: pane.task_id,
                cwd: pane.cwd,
                project_id: pane.project_id,
            }
        }
    }

    fn monitor(&self) -> Element {
        rsx! {
            LazyMonitor {}
        }
    }

    fn monitor_detail_layer(&self, left_inset_class: &'static str) -> Element {
        rsx! {
            MonitorDetailLayer { left_inset_class }
        }
    }

    fn knowledge_graph(&self) -> Element {
        rsx! {
            LazyKnowledgeGraph {}
        }
    }

    fn knowledge_graph_detail_layer(
        &self,
        bottom_inset_class: &'static str,
        left_inset_class: &'static str,
    ) -> Element {
        rsx! {
            KnowledgeGraphDetailLayer { bottom_inset_class, left_inset_class }
        }
    }

    fn workflows_page_body(&self) -> Element {
        rsx! {
            WorkflowsPageBody {}
        }
    }

    fn workflows_detail_layer(&self, inset_class: &'static str) -> Element {
        rsx! {
            WorkflowsDetailLayer { inset_class }
        }
    }

    fn command_terminal_layer(&self, on_hide: Callback) -> Element {
        rsx! {
            CommandTerminalLayer { onhide: on_hide, host: CommandTerminalHost::Window }
        }
    }

    fn command_terminal_browser_bridge(&self, scope_project_id: String) -> Element {
        rsx! {
            CommandTerminalBrowserBridge { scope_project_id: Some(scope_project_id) }
        }
    }

    fn command_terminal_browser_host(&self, scope_project_id: String) -> Element {
        rsx! {
            CommandTerminalBrowserHost { scope_project_id: Some(scope_project_id) }
        }
    }

    fn task_window_layer(&self, layer: TaskWindowLayer) -> Element {
        rsx! {
            TaskLayer { layer }
        }
    }

    fn changes_panel(&self, panel: ChangesPanel) -> Element {
        rsx! {
            changes_panel::ChangesPanel {
                entity_id: panel.entity_id,
                is_focused: true,
                scroll_key: panel.scroll_key,
                project_path: panel.project_path,
                worktree_path: panel.worktree_path,
                base_branch: panel.base_branch,
                task: panel.task,
                completed_changes: panel.completed_changes,
                file_pop_out_params: panel.file_pop_out_params,
            }
        }
    }

    fn completed_changes_empty(&self, reason: GitTaskChangesEmptyReason) -> Element {
        rsx! {
            CompletedChangesEmpty { reason }
        }
    }

    fn completed_changes_entity_id(&self, task_id: &str) -> String {
        completed_changes_tab::completed_changes_entity_id(task_id)
    }

    fn use_task_changes(&self, project_id: &str, task_id: &str) -> TaskChanges {
        let (read, _) = use_task_report::use_task_changes(project_id, task_id);
        TaskChanges {
            changes: read.changes,
            is_loading: read.is_loading,
            error: read.error,
        }
    }

    /// Nothing shows `shows_editor_boot_spinner`: the viewer is part of the program, and there at once.
    fn diff_viewer(&self, viewer: DiffViewer) -> Element {
        rsx! {
            DiffErrorBoundary {
                diff_viewer::DiffViewer {
                    content: viewer.content,
                    file_path: viewer.file_path,
                    content_file_path: Some(viewer.content_file_path),
                    scroll_key: viewer.scroll_key,
                    status: viewer.entry.status,
                    binary: viewer.entry.binary,
                    view_mode: viewer.view_mode,
                    on_view_mode_change: viewer.on_view_mode_change,
                    is_focused: true,
                    blame_eligible: viewer.blame_eligible,
                    content_scope: viewer.content_scope,
                    linked_files: viewer.linked_files,
                }
            }
        }
    }

    fn warm_diff(
        &self,
        original: &'static str,
        modified: &'static str,
        on_drawn: Callback,
    ) -> Element {
        rsx! {
            WarmDiff { original, modified, on_drawn }
        }
    }

    fn diff_content_from_seed(&self, seed: &Value, file_path: &str) -> Option<DiffContent> {
        diff_content::diff_content_from_seed(seed, file_path)
    }

    fn is_same_diff_content(&self, first: &DiffContent, second: &DiffContent) -> bool {
        diff_content::is_same_diff_content(first, second)
    }

    fn fetch_diff_content(
        &self,
        input: GitFileContentInput,
        binary: bool,
        previous: Option<Shared<DiffContent>>,
    ) -> Answer<DiffContent> {
        let changes = &self.app().changes;
        let reads = changes.reads();
        Box::pin(changes.start(async move {
            diff_content::fetch_diff_content(&reads, input, binary, previous.as_deref()).await
        }))
    }

    fn open_changes_file_window(&self, params: PopOutChangesFileParams) {
        let app = self.app();
        let (core, toasts) = (app.core.clone(), app.stores.toasts.clone());
        // It goes on by itself, and tells of a refusal.
        drop(app.changes.start(async move {
            let tell = |toast| drop(toasts.add_toast(toast));
            open_file_window::open_changes_file_window(&core, tell, params, None).await;
        }));
    }
}
