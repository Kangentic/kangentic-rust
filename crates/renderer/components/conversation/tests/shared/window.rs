//! What the layout asks of a window besides what the dialogs do.

use std::future::{pending, poll_fn, ready};
use std::rc::Rc;
use std::task::Poll;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_hooks::input::use_command_bar::{CommandBarWindow, OpenPanel};
use kangentic_ui_hooks::input::use_cycle_shortcuts::{CycleHost, CycleWindow, TerminalFocus};
use kangentic_ui_hooks::terminal::use_focused_sessions_sync::{
    FocusedSessionsWindow, TerminalWindow,
};
use kangentic_ui_hooks::terminal::use_mobile_terminal_streams_sync::MobileStreamsWindow;
use kangentic_ui_hooks::terminal::use_terminal_resize::TerminalPanelWindow;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_stores::announcements::AnnouncementsWindow;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphWindow;
use kangentic_ui_stores::monitor::MonitorWindow;
use kangentic_ui_stores::pop_out::PopOutWindow;
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::sessions::SessionReplicaWindow;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::updater::UpdaterWindow;
use kangentic_ui_stores::usage_dashboard::UsageDashboardWindow;
use kangentic_ui_stores::workflows::{BlockerCard, TerminalGrid, WorkflowTaskEdit, WorkflowWindow};
use kangentic_ui_stores::workflows_page::WorkflowsPageWindow;
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::{CommandTerminalPromptLaunch, SessionWindow};
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::page::Spawn;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::dialogs::FakeWindow;

/// Writes down what was asked, and answers after the code that asked has gone on.
fn call<T: DeserializeOwned + 'static>(
    window: &FakeWindow,
    name: &'static str,
    given: Value,
) -> Answer<T> {
    window.asked.borrow_mut().push((name, given));
    let answer = window.answers.borrow().get(name).cloned();
    let wait = window.waits.borrow().get(name).map(|wait| wait());
    Box::pin(async move {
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

/// Methods that ask the main process with what they are given.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $type:ty),*) -> $answer:ty = $method:literal;)*) => {
        $(fn $name(&self, $($argument: $type),*) -> Answer<$answer> {
            call(self, $method, json!([$($argument),*]))
        })*
    };
}

/// Methods that do nothing, and questions that nothing here asks, which stay open.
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

impl AnnouncementsWindow for FakeWindow {
    asks! {
        fn announcement_history() -> Vec<AnnouncementArchiveEntry> = "announcements.getHistory";
        fn mark_announcement_read(id: &str) -> () = "announcements.markRead";
    }
}

impl UpdaterWindow for FakeWindow {
    asks! {
        fn update_status() -> UpdateStatus = "updater.getStatus";
        fn release_history() -> ReleaseHistoryResult = "updater.getReleaseHistory";
        fn check_for_update() -> () = "updater.checkForUpdate";
        fn install_update() -> UpdateInstallAnswer = "updater.installUpdate";
        fn cancel_install() -> () = "updater.cancelInstall";
    }
}

impl PopOutWindow for FakeWindow {
    quiet! {
        fn open_pop_outs() -> Vec<String>;
    }
}

impl FeatureWindow for FakeWindow {
    quiet! {
        fn track_feature_used(&'static str);
    }
}

impl MonitorWindow for FakeWindow {
    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    quiet! {
        fn monitor_snapshot() -> MonitorSnapshot;
        fn subscribe_monitor() -> MonitorSnapshot;
        fn unsubscribe_monitor() -> ();
        fn clear_timer(u64);
    }
}

impl UsageDashboardWindow for FakeWindow {
    quiet! {
        fn dashboard_stats(&UsageStatsScope, &OrUnknown<UsageTimePeriod>, Option<UsageDayDrill>, Option<UsageCustomWindow>) -> UsageDashboardStats;
    }
}

impl KnowledgeGraphWindow for FakeWindow {
    quiet! {
        fn graph_snapshot(Option<&str>, Option<&str>) -> Option<KnowledgeGraphSnapshotWire>;
        fn refresh_graph(&str) -> Option<KnowledgeGraphBuildProgress>;
        fn graph_projects() -> Vec<KnowledgeGraphProjectSummary>;
        fn answer_from_graph(&str, Option<&str>, Option<&str>, &str, &KnowledgeGraphAnswerContext) -> KnowledgeGraphAnswerResult;
        fn prewarm_answer(&KnowledgeGraphAnswerPrewarm);
        fn end_answer_chat(&str);
    }
}

impl WorkflowsPageWindow for FakeWindow {
    quiet! {
        fn close_workflow_windows();
        fn focus_workflows_pop_out() -> ();
    }
}

impl WorkflowWindow for FakeWindow {
    quiet! {
        fn workflow_detail(&str, &str) -> WorkflowDetail;
        fn create_workflow(&str, Option<&str>) -> Workflow;
        fn list_workflows(&str) -> Vec<WorkflowSummary>;
        fn list_all_workflows() -> Vec<WorkflowListEntry>;
        fn list_supersessions(&str) -> Vec<WorkflowSupersession>;
        fn rename_workflow(&str, &str, &str) -> Workflow;
        fn delete_workflow(&str, &str, Option<&WorkflowDeleteOptions>) -> WorkflowDeleteReport;
        fn start_workflow(&str, &str, &[String]) -> WorkflowStartReport;
        fn pause_workflow(&str, &str) -> WorkflowPauseReport;
        fn resume_workflow(&str, &str) -> WorkflowResumeReport;
        fn add_workflow_task(&str, &str, &WorkflowTaskInput) -> String;
        fn update_workflow_task(&str, &str, &str, &WorkflowTaskEdit) -> ();
        fn remove_workflow_task(&str, &str, &str) -> ();
        fn set_workflow_link(&str, &str, &str, &str, bool) -> ();
        fn list_join_candidates(&str, &str, &str) -> Vec<WorkflowJoinCandidate>;
        fn add_card_blocker(&str, &str, &str, &BlockerCard) -> ();
        fn set_workflow_route(&str, &str, &str, &[String]) -> ();
        fn set_workflow_wait(&str, &str, &str, &[String]) -> ();
        fn set_task_plan_approval(&str, &str, &str, Option<PlanApproval>) -> ();
        fn set_workflow_positions(&str, &str, Option<&[WorkflowCanvasPosition]>) -> ();
        fn open_workflow_agent(&str, &str, Option<TerminalGrid>) -> WorkflowAgentStatus;
        fn resume_workflow_agent(&str, &str, Option<TerminalGrid>) -> WorkflowAgentStatus;
        fn pause_workflow_agent(&str, &str) -> ();
    }
}

impl SessionReplicaWindow for FakeWindow {
    quiet! {
        fn kill_session(&str) -> ();
        fn suspend_session(&str, Option<&str>) -> ();
        fn resume_session_on_open(&str, Option<&str>) -> ();
        fn live_session(&str, Option<&str>) -> Option<Session>;
        fn resume_session(&str, Option<&str>, Option<&str>) -> Option<Session>;
        fn list_sessions() -> Vec<Session>;
        fn session_usage(Option<&str>) -> IndexMap<String, SessionUsage>;
        fn session_activity() -> IndexMap<String, ActivityState>;
        fn session_activity_reasons() -> IndexMap<String, ActivityReason>;
        fn session_events(Option<&str>) -> IndexMap<String, Vec<SessionEvent>>;
        fn session_first_output() -> IndexMap<String, bool>;
        fn spawn_progress() -> IndexMap<String, String>;
        fn session_message_trails() -> IndexMap<String, Vec<AssistantMessageTrailEntry>>;
        fn session_queue() -> QueueSnapshot;
        fn spawn_session(&Value, Option<&str>) -> Session;
        fn reset_session(&str, Option<&str>) -> ();
        fn report_sync_failure(&'static str, &CaughtError);
        fn claim_terminal_focus(Option<&str>);
    }
}

impl SessionWindow for FakeWindow {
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
        fn spawn_transient(SpawnTransientSessionInput) -> SpawnTransientSessionResult;
        fn kill_transient(&str, bool) -> ();
        fn set_transient_branch(&str, &str) -> ();
        fn inject_settings(SessionInjectSettingsInput) -> SessionInjectSettingsResult;
        fn start_shell(&str, &ShellPaneOwner) -> Session;
        fn worktree_head(&str) -> GitWorktreeHeadResult;
        fn save_detail_view_state(&str, &TaskDetailViewState, Option<&str>) -> ();
        fn crashed_surfaces() -> IndexMap<String, BrowserCrashKind>;
        fn offscreen_surfaces() -> Vec<BrowserOffscreenSurface>;
        fn upsert_session(&Shared<Session>);
        fn claim_arrival_focus(&str);
        fn clear_timer(u64);
    }
}

/// The window with the settings and the prompts that wait, which the Command Terminal takes from.
pub struct CommandWindow {
    pub window: Rc<FakeWindow>,
    pub configs: Configs,
    pub sessions: Sessions,
}

impl Spawn for CommandWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        Spawn::spawn(&*self.window, work);
    }
}

impl HooksWindow for CommandWindow {
    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(&*self.window)
    }

    fn add_toast(&self, toast: NewToast) {
        HooksWindow::add_toast(&*self.window, toast);
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        HooksWindow::open_task(&*self.window, project_id, task_id);
    }
}

impl CommandBarWindow for CommandWindow {
    /// The terminals of a project were looked for already.
    fn wait_for_command_terminal_restore(&self, _: &str) -> Answer<bool> {
        Box::pin(ready(Ok(true)))
    }

    fn focus_pop_out(&self, window: &PopOutDescriptor) {
        let given = json!([window.kind().as_str()]);
        self.window.asked.borrow_mut().push(("popOut.focus", given));
    }

    fn leave_settings(&self) -> bool {
        self.configs.leave_settings()
    }

    fn save_command_terminal_open_project(&self, project_id: Option<&str>) {
        self.configs.save_command_terminal_open_project(project_id);
    }

    fn take_prompt_launch(&self) -> Option<Shared<CommandTerminalPromptLaunch>> {
        self.sessions.take_command_terminal_prompt_launch(None)
    }

    quiet! {
        fn reconcile_command_terminal_windows();
        fn clear_panel_enter_skip();
        fn start_board_prompt_in_background(&str, &str, Option<OpenPanel>);
        fn toast_no_terminal_for_board_prompt();
    }
}

impl TerminalPanelWindow for FakeWindow {
    fn run_panel_layout_change(&self, change: Box<dyn FnOnce()>) {
        change();
    }

    fn save_config(&self, patch: &ConfigPatch) {
        self.asked.borrow_mut().push(("config.set", json!([patch])));
    }

    quiet! {
        fn claim_arrival_focus(Option<&str>);
        fn refit_terminals();
    }
}

impl CycleHost for FakeWindow {
    fn board_windows(&self) -> Vec<CycleWindow> {
        Vec::new()
    }

    fn command_windows(&self) -> Vec<CycleWindow> {
        Vec::new()
    }

    fn expanded_command_window_id(&self) -> Option<String> {
        None
    }

    fn is_command_layer_mounted(&self) -> bool {
        false
    }

    fn on_workspace_restored(&self, _: Rc<dyn Fn(&str)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn focused_terminal_session_id(&self) -> Option<String> {
        None
    }

    fn is_board_view(&self) -> bool {
        true
    }

    fn show_board_of_task(&self, _: &str) {}

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, OpenProjectOutcome> {
        Box::pin(pending())
    }

    fn sidebar_order(&self, projects: &[Project], _: &[ProjectGroup]) -> Vec<Project> {
        projects.to_vec()
    }

    fn select_active_session(&self, session_id: &str) {
        self.asked
            .borrow_mut()
            .push(("selects", json!([session_id])));
    }

    fn open_task(&self, task_id: &str) {
        self.asked.borrow_mut().push(("opens", json!([task_id])));
    }

    quiet! {
        fn focus_board_window(&str);
        fn focus_command_window(&str);
        fn expand_command_window(&str);
        fn show_board();
    }
}

impl TerminalFocus for FakeWindow {
    fn focused_window_id(&self) -> Option<String> {
        None
    }

    fn is_in_terminal(&self) -> bool {
        false
    }

    quiet! {
        fn focus_window_terminal(&str);
    }
}

impl FocusedSessionsWindow for FakeWindow {
    fn board_windows(&self) -> Vec<TerminalWindow> {
        Vec::new()
    }

    fn command_windows(&self) -> Vec<TerminalWindow> {
        Vec::new()
    }

    fn on_windows_changed(&self, _: Rc<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    quiet! {
        fn set_focused(Vec<String>);
    }
}

impl MobileStreamsWindow for FakeWindow {
    fn on_terminal_streams_changed(&self, _: Box<dyn Fn(Vec<String>)>) -> Subscription {
        Subscription::new(|| {})
    }

    quiet! {
        fn terminal_streams() -> Vec<String>;
    }
}
