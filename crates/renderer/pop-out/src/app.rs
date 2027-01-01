//! What the windows need of the rest of the app. Whoever starts a window gives one [`PopOutApp`] to its
//! components, with parts that have no decision in them. A test gives fakes.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, AppConfigDiffViewMode, ArtifactBuildEndedEvent,
    ArtifactPublishEndedEvent, AssistantMessageTrailEntry, DesignGuideChangedEvent,
    GitDiffFileEntry, GitDiffRange, GitDiffScope, GitFileContentInput, GitTaskChangesEmptyReason,
    GitTaskChangesResult, LocalArtifactsChangedEvent, MonitorSnapshot, MonitorView, OrUnknown,
    PopOutChangesFileParams, PopOutTaskParams, Project, QueueSnapshot, SessionEvent, SessionUsage,
    Task, WorkflowChangedEvent,
};
use kangentic_ui_kit::link::Core;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_utils_text::window_closing::WindowClosing;
use kangentic_window_api::messages::{Push, window};
use serde_json::Value;

use super::page::PopOutPage;
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::{Life, Screens, ask};
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_stores_board::{Board, Ids, Running, Sessions, Shared, Subscription, start};

/// The parts of a [`PopOutApp`].
pub struct PopOutParts {
    pub core: Core,
    pub sessions: Sessions,
    pub board: Board,
    pub stores: Rc<dyn AppStores>,
    pub windows: Rc<dyn TaskWindows>,
    pub screens: Rc<dyn AppScreens>,
    pub pushes: Rc<dyn Pushes>,
    pub page: Rc<dyn PopOutPage>,
    /// Which terminals this window shows, for whoever waits for one to come back.
    pub focused_terminals: Rc<FocusedTerminals>,
    pub webgl: WebglAttachments,
    /// macOS draws the buttons of a window itself (`IS_MAC`).
    pub is_mac: bool,
}

/// The app, as the code of the windows sees it. A clone is the same one.
#[derive(Clone)]
pub struct PopOutApp(Rc<PopOutParts>);

impl PartialEq for PopOutApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for PopOutApp {
    type Target = PopOutParts;

    fn deref(&self) -> &PopOutParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_pop_out_app_provider(app: impl FnOnce() -> PopOutApp) -> PopOutApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_pop_out_app() -> PopOutApp {
    use_context::<PopOutApp>()
}

impl PopOutApp {
    #[must_use]
    pub fn new(parts: PopOutParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Runs work up to its first wait at once, and the rest without anybody waiting for it. It goes on when
    /// the component that started it is gone, so it asks its [`Life`] before it shows anything.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.stores.spawn(rest), work)
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.stores.spawn(rest), message)
    }

    /// Changes the session store together with the other changes of this moment.
    pub(crate) fn enqueue(&self, update: impl FnOnce(&Self) + 'static) {
        let app = self.clone();
        self.stores
            .enqueue_session_update(Box::new(move || update(&app)));
    }

    /// Hears a push until `life` ends. The listener may change what the screens show.
    pub fn hear<Message: Push>(&self, life: &Life, listener: impl Fn(Message) + 'static) {
        let screens = Screens::here();
        let hear = move |push: Value| {
            let _screens = screens.enter();
            match serde_json::from_value(push) {
                Ok(push) => listener(push),
                Err(error) => {
                    tracing::error!(method = Message::METHOD, %error, "a push could not be read")
                }
            }
        };
        life.keep(self.pushes.hear(Message::CHANNEL, Box::new(hear)));
    }

    /// `reportRendererFailure('pop_out', ...)`
    pub(crate) fn report(&self, operation: &'static str, error: &CaughtError) {
        self.stores.report_failure("pop_out", operation, error);
    }

    /// `closeThisWindow`
    pub fn close_this_window(&self) {
        window_closing().close_this_window(|| drop(self.ask(window::Close {})));
    }
}

static CLOSING: GlobalSignal<Rc<WindowClosing>> = Signal::global(Rc::default);

/// Whether this window is on its way out. A component or one of its events asks for it, and whatever acts later keeps it.
#[must_use]
pub fn window_closing() -> Rc<WindowClosing> {
    Rc::clone(&CLOSING.peek())
}

/// Hears what the main process tells a window by itself. `channel` is [`Push::CHANNEL`].
pub trait Pushes {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription;
}

/// The other stores of a window. A function has the name of its action in the original. An action that gives
/// back an answer has started when it returns, and goes on when the answer is dropped.
///
/// One that gives a value of a store reads a signal, so the component that calls it is drawn again when the
/// value changes.
pub trait AppStores: SessionWindow {
    // project-store
    fn load_projects(&self);
    /// Never fails: a read that failed leaves no project open.
    fn load_current_project(&self) -> LocalBoxFuture<'static, ()>;
    fn set_current_project(&self, project: Project);
    /// `currentProject?.path`
    fn current_project_path(&self) -> Option<String>;

    // config-store
    /// The settings the open project has.
    fn config(&self) -> Shared<AppConfig>;
    fn is_config_loaded(&self) -> bool;
    /// Calls `listener` after every change of the store, until what comes back is dropped.
    fn on_config_change(&self, listener: Box<dyn Fn()>) -> Subscription;
    fn load_config(&self) -> Answer<()>;
    fn load_agent_list(&self) -> Answer<()>;
    /// `updateConfig({ diffViewMode })`
    fn set_diff_view_mode(&self, mode: AppConfigDiffViewMode);

    // pop-out-store
    /// `openInstanceKeys`
    fn open_pop_outs(&self) -> Ids;
    fn set_open_pop_outs(&self, keys: Vec<String>);

    // session-store, the part that follows the main process
    /// Gives back whether this read was the last one asked for, and so the one that shows.
    fn sync_sessions(&self) -> Answer<bool>;
    fn sync_queue_snapshot(&self);
    fn remove_session(&self, session_id: &str);
    /// `updateSessionStatus` with `exited`
    fn mark_session_exited(&self, session_id: &str, exit_code: kangentic_shared_types::Number);
    fn mark_first_output(&self, session_id: &str);
    fn update_activity(&self, session_id: &str, state: ActivityState, reason: ActivityReason);
    fn update_message_trail(&self, session_id: &str, entries: Vec<AssistantMessageTrailEntry>);
    fn set_queue_snapshot(&self, snapshot: QueueSnapshot);
    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>);

    // lib/session-update-coalescer
    /// Runs a change of the session store together with the others of this moment.
    fn enqueue_session_update(&self, update: Box<dyn FnOnce()>);
    fn enqueue_usage(&self, session_id: &str, usage: SessionUsage);
    fn enqueue_event(&self, session_id: &str, event: SessionEvent);

    // monitor-store
    fn open_monitor(&self);
    fn hydrate_monitor_view(&self, view: &MonitorView);
    fn apply_monitor_activity(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: ActivityReason,
    );
    fn apply_monitor_snapshot(&self, snapshot: MonitorSnapshot);
    fn load_monitor_snapshot(&self);

    // knowledge-graph-store
    /// `open(null)`. The original's store also hears four pushes from here on. The one of `ui-stores` does not, so
    /// this passes them on: `onAnswerStream`, `onGraphBuildProgress`, `onGraphChanged` and `config.onChanged`.
    fn open_knowledge_graph(&self);
    fn close_knowledge_graph(&self);

    // usage-dashboard-store
    fn open_usage_dashboard(&self);

    // workflow-store and workflows-page-store
    fn load_all_workflows(&self);
    fn load_watched_workflows(&self);
    fn handle_workflow_changed(&self, event: &WorkflowChangedEvent);
    fn is_workflow_watched(&self, workflow_id: &str) -> bool;
    fn has_watched_workflows(&self) -> bool;
    fn open_workflows_page(&self);
    fn open_workflow(&self, home_project_id: &str, workflow_id: &str);

    // local-artifacts-store, and handleArtifactsChanged
    fn apply_publish_ended(&self, event: &ArtifactPublishEndedEvent);
    fn apply_build_ended(&self, event: &ArtifactBuildEndedEvent);
    fn load_known_artifact_tasks(&self);
    /// `showDesignGuideToast`
    fn show_design_guide_toast(&self, event: &DesignGuideChangedEvent);
    fn handle_artifacts_changed(&self, event: &LocalArtifactsChangedEvent);
}

/// The windows inside a window: the terminals of the Command Terminal, and the task of a task's own window
/// (`commandWindowManager` and `monitorWindowManager`). The functions named `use_` are hooks.
pub trait TaskWindows {
    /// The slot of each open terminal window, in the order they were opened. Read from a signal.
    fn command_terminal_slots(&self) -> Vec<String>;
    /// Read from a signal.
    fn has_task_window(&self) -> bool;
    /// `monitorDetailAnchor`: what names a task among the windows.
    fn task_anchor(&self, project_id: &str, task_id: &str) -> String;
    fn is_anchor_open(&self, anchor: &str) -> bool;
    /// Opens a task's window with no entrance, and gives back its id.
    fn open_task_window(&self, anchor: &str, title: &str) -> String;
    fn maximize_task_window(&self, window_id: &str);
    fn first_task_window(&self) -> Option<String>;
    /// Closes a window as its own close button does, which can ask first.
    fn request_window_close(&self, window_id: &str);

    /// `useDetailOwnershipSync` for the host `task-pop-out`
    fn use_task_pop_out_sync(&self);
    fn use_monitor_detail_ownership(&self);
    fn use_workflows_detail_ownership(&self);
    fn use_close_command_window_on_removal(&self);
}

/// The components other crates own. Each draws one, with its properties as parameters.
pub trait AppScreens {
    /// `draw` draws the element the tip explains, with the attributes it gets last: `..tip`.
    fn tooltip(&self, label: String, draw: DrawTrigger) -> Element;
    /// `class` stands in for the usual `h-full`.
    fn centered_spinner(
        &self,
        class: Option<&'static str>,
        test_id: Option<&'static str>,
    ) -> Element;
    fn error_boundary(&self, children: Element) -> Element;
    fn panel_error_boundary(
        &self,
        panel: &'static str,
        message: String,
        children: Element,
    ) -> Element;
    fn toast_container(&self, bottom_offset_px: u32) -> Element;
    fn window_dictation(&self) -> Element;

    fn stats_dashboard(&self) -> Element;
    fn shell_pane(&self, session_id: String) -> Element;
    fn browser_pane(&self, pane: BrowserPane) -> Element;
    fn monitor(&self) -> Element;
    fn monitor_detail_layer(&self, left_inset_class: &'static str) -> Element;
    fn knowledge_graph(&self) -> Element;
    fn knowledge_graph_detail_layer(
        &self,
        bottom_inset_class: &'static str,
        left_inset_class: &'static str,
    ) -> Element;
    fn workflows_page_body(&self) -> Element;
    fn workflows_detail_layer(&self, inset_class: &'static str) -> Element;

    /// `CommandTerminalLayer` with the host `window`
    fn command_terminal_layer(&self, on_hide: Callback) -> Element;
    fn command_terminal_browser_bridge(&self, scope_project_id: String) -> Element;
    fn command_terminal_browser_host(&self, scope_project_id: String) -> Element;

    /// The one task of a task's own window (`WindowManagerLayer`).
    fn task_window_layer(&self, layer: TaskWindowLayer) -> Element;

    fn changes_panel(&self, panel: ChangesPanel) -> Element;
    fn completed_changes_empty(&self, reason: GitTaskChangesEmptyReason) -> Element;
    fn completed_changes_entity_id(&self, task_id: &str) -> String;
    /// `useTaskChanges`, a hook
    fn use_task_changes(&self, project_id: &str, task_id: &str) -> TaskChanges;

    /// `DiffViewer` inside `DiffErrorBoundary`
    fn diff_viewer(&self, viewer: DiffViewer) -> Element;
    /// A diff of two short texts that nobody sees, so that the first real one is there sooner. `on_drawn`
    /// runs once it is drawn.
    fn warm_diff(
        &self,
        original: &'static str,
        modified: &'static str,
        on_drawn: Callback,
    ) -> Element;
    fn diff_content_from_seed(&self, seed: &Value, file_path: &str) -> Option<DiffContent>;
    fn is_same_diff_content(&self, first: &DiffContent, second: &DiffContent) -> bool;
    fn fetch_diff_content(
        &self,
        input: GitFileContentInput,
        binary: bool,
        previous: Option<Shared<DiffContent>>,
    ) -> Answer<DiffContent>;
    fn open_changes_file_window(&self, params: PopOutChangesFileParams);
}

/// Draws the element a tooltip explains.
pub type DrawTrigger = Box<dyn Fn(Vec<Attribute>) -> Element>;

/// The properties of `BrowserPane`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserPane {
    pub session_id: String,
    pub task_id: String,
    pub cwd: String,
    pub project_id: String,
}

/// The properties of `ChangesPanel`. It is always the focused one in a window of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangesPanel {
    pub entity_id: String,
    pub scroll_key: String,
    pub project_path: String,
    pub worktree_path: Option<String>,
    pub base_branch: String,
    pub task: Shared<Task>,
    pub file_pop_out_params: PopOutTaskParams,
    pub completed_changes: Option<Shared<GitTaskChangesResult>>,
}

/// What `useTaskChanges` knows so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskChanges {
    pub changes: Option<Shared<GitTaskChangesResult>>,
    pub is_loading: bool,
    pub error: Option<String>,
}

/// Which two states of the repository a diff compares.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffContentScope {
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    pub scope: Option<GitDiffScope>,
    pub commit_oid: Option<String>,
    pub range: Option<GitDiffRange>,
}

/// The properties of `DiffViewer`. It is always the focused one in a window of its own.
#[derive(Clone, PartialEq)]
pub struct DiffViewer {
    pub content: Shared<DiffContent>,
    pub file_path: String,
    /// The file `content` belongs to.
    pub content_file_path: String,
    pub scroll_key: String,
    pub entry: GitDiffFileEntry,
    pub view_mode: OrUnknown<AppConfigDiffViewMode>,
    pub on_view_mode_change: Callback<AppConfigDiffViewMode>,
    pub blame_eligible: bool,
    pub shows_editor_boot_spinner: bool,
    pub content_scope: DiffContentScope,
    pub linked_files: LinkedFiles,
}

/// The files of the same change, which a link in a rendered document can open.
#[derive(Clone, PartialEq)]
pub struct LinkedFiles {
    pub listed: Ids,
    pub open: Callback<String>,
}

/// The properties of the `WindowManagerLayer` of a task's own window.
#[derive(Clone, PartialEq)]
pub struct TaskWindowLayer {
    pub portal_host_id: &'static str,
    pub overlay_test_id: &'static str,
    pub overlay_class: &'static str,
    /// Its one task fills the window of the system, and has that window's buttons.
    pub owns_os_window: bool,
    /// What the task's own close button does.
    pub request_close: Callback,
}
