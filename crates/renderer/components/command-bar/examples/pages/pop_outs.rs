//! The stores a window of its own reads. The Command Terminal asks them for one thing: which windows are open.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_command_bar::command_terminal_page::CommandTerminalPage;
use kangentic_ui_pop_out::app::{AppStores, PopOutApp, PopOutParts};
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Ids, Shared, Subscription};
use serde_json::Value;

use crate::quiet_app::quiet_app;

/// The windows that are open, for the components that draw them.
static OPEN: GlobalSignal<Ids> = Signal::global(Ids::default);

pub fn show_open(page: &CommandTerminalPage) {
    let open = page.windows.pop_outs.get().open_instance_keys.clone();
    if *OPEN.peek() != open {
        *OPEN.write() = open;
    }
}

struct Stores;

/// Functions that nobody calls here. One with an answer never gives it.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { std::future::pending().boxed_local() }
    };
}

impl Window for Stores {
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
        fn spawn(LocalBoxFuture<'static, ()>);
        fn add_toast(Toast);
        fn report_failure(&'static str, &'static str, &CaughtError);
    }
}

impl SessionWindow for Stores {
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

impl AppStores for Stores {
    fn load_current_project(&self) -> LocalBoxFuture<'static, ()> {
        std::future::ready(()).boxed_local()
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
        fn load_projects();
        fn set_current_project(Project);
        fn load_config() -> Answer<()>;
        fn load_agent_list() -> Answer<()>;
        fn set_diff_view_mode(AppConfigDiffViewMode);
        fn set_open_pop_outs(Vec<String>);
        fn sync_sessions() -> Answer<bool>;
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

/// An app in which nothing happens but what the page's own core is asked.
pub fn pop_out_app(page: &CommandTerminalPage) -> PopOutApp {
    let quiet = quiet_app();
    PopOutApp::new(PopOutParts {
        core: page.windows.core.clone(),
        sessions: quiet.sessions.clone(),
        board: quiet.board.clone(),
        stores: Rc::new(Stores),
        windows: Rc::clone(&quiet.windows),
        screens: Rc::clone(&quiet.screens),
        pushes: Rc::clone(&quiet.pushes),
        page: Rc::clone(&quiet.page),
        focused_terminals: Rc::clone(&quiet.focused_terminals),
        webgl: quiet.webgl.clone(),
        is_mac: false,
    })
}
