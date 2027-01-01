//! What the layout asks about windows of the system. It reads only which ones are open.

use std::future::{pending, ready};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::*;
use kangentic_ui_kit::link::{Core, FakeCore};
use kangentic_ui_pop_out::app::{
    AppScreens, AppStores, BrowserPane, ChangesPanel, DiffViewer, DrawTrigger, PopOutApp,
    PopOutParts, Pushes, TaskChanges, TaskWindowLayer, TaskWindows,
};
use kangentic_ui_pop_out::page::BrowserPage;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_stores_board::{Board, Ids, Sessions, Shared, Subscription};
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_window_api::messages::pop_out;
use kangentic_window_api::window_start::WindowStart;
use serde_json::{Value, json};

use super::dialogs::FakeWindow;

static OPEN: GlobalSignal<Ids> = Signal::global(Ids::default);

/// Shows the components below which windows are open.
pub fn use_open_windows(pop_outs: &PopOuts) {
    use_hook(|| {
        *OPEN.write() = pop_outs.get().open_instance_keys.clone();
        let screens = Screens::here();
        let follows = pop_outs.store().subscribe(move |state, _| {
            let _screens = screens.enter();
            *OPEN.write() = state.open_instance_keys.clone();
        });
        Rc::new(follows)
    });
}

struct Nothing;

/// Functions that do nothing, and questions that stay open.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { Box::pin(pending()) }
    };
}

/// Components that nothing here draws.
macro_rules! empty {
    ($(fn $name:ident($($argument:ty),*);)*) => {
        $(fn $name(&self, $(_: $argument),*) -> Element { VNode::empty() })*
    };
}

impl AppStores for FakeWindow {
    fn load_current_project(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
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
        fn load_config() -> ();
        fn sync_sessions() -> bool;
        fn load_projects();
        fn set_current_project(Project);
        fn load_agent_list() -> ();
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

impl TaskWindows for Nothing {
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

impl AppScreens for Nothing {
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
        fn fetch_diff_content(GitFileContentInput, bool, Option<Shared<DiffContent>>) -> DiffContent;
        fn open_changes_file_window(PopOutChangesFileParams);
    }
}

impl Pushes for Nothing {
    fn hear(&self, _: &'static str, _: Box<dyn Fn(Value)>) -> Subscription {
        Subscription::new(|| {})
    }
}

/// Writes down which window is opened and which one is brought to the front.
fn core(window: &Rc<FakeWindow>) -> Core {
    let core = FakeCore::default();
    let opens = window.clone();
    core.answer(move |ask: pop_out::Open| {
        let given = json!([ask.descriptor.kind().as_str()]);
        opens.asked.borrow_mut().push(("popOut.open", given));
        Ok(true)
    });
    let focuses = window.clone();
    core.answer(move |ask: pop_out::Focus| {
        let given = json!([ask.descriptor.kind().as_str()]);
        focuses.asked.borrow_mut().push(("popOut.focus", given));
        Ok(true)
    });
    Core::new(core)
}

pub fn app(
    window: &Rc<FakeWindow>,
    sessions: Sessions,
    board: Board,
    focused_terminals: Rc<FocusedTerminals>,
    webgl: WebglAttachments,
) -> PopOutApp {
    PopOutApp::new(PopOutParts {
        core: core(window),
        sessions,
        board,
        stores: window.clone(),
        windows: Rc::new(Nothing),
        screens: Rc::new(Nothing),
        pushes: Rc::new(Nothing),
        page: Rc::new(BrowserPage::new(WindowStart::read::<&str>(&[]), |_| false)),
        focused_terminals,
        webgl,
        is_mac: false,
    })
}
