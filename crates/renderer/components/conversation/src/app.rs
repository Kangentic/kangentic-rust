//! What is around the screens needs of the rest of the app. Whoever starts a window of the system gives one
//! [`LayoutApp`] to its components.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{OnboardingStepKey, Project, UpdatePhase, UpdateStatus};
use kangentic_ui_backlog::backlog_dialogs::BacklogDialogs;
use kangentic_ui_backlog::view::backlog_view::BacklogView;
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_board::open::CommandTerminalControl;
use kangentic_ui_board::toolbar::host_degraded_strip::HostDegradedStrip;
use kangentic_ui_board::toolbar::prompts_button::PromptLaunch;
use kangentic_ui_board::toolbar::view_toggle::ViewToggle;
use kangentic_ui_common::page::document;
use kangentic_ui_dialogs::add_project_dialogs::AddProjectDialogs;
use kangentic_ui_dialogs::leftover_processes_dialog::LeftoverProcessesDialog;
use kangentic_ui_dialogs::project_path_missing_dialog::ProjectPathMissingDialog;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_settings_panel::settings::lazy_settings_panel::SettingsPanel;
use kangentic_ui_stats::stats_page::StatsPage;
use kangentic_ui_stores::announcements::Announcements;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraph;
use kangentic_ui_stores::monitor::Monitor;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_stores::workflows::WorkflowsState;
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores::{Board, Shared, Store};
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::dev_restart::{DevRestart, DevRestartHost};
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_window_manager::WindowLayer;

/// The parts of a [`LayoutApp`].
pub struct LayoutParts {
    pub toasts: Toasts,
    pub configs: Configs,
    pub projects: Projects,
    pub board: Board,
    pub sessions: Sessions,
    pub workflows: Store<WorkflowsState>,
    // The pages that lie over the board. One shows at a time.
    pub announcements: Announcements,
    pub updater: Updater,
    pub usage: UsageDashboard,
    pub monitor: Monitor,
    pub knowledge_graph: KnowledgeGraph,
    pub workflows_page: WorkflowsPage,
    pub clock: Rc<dyn Clock>,
    pub is_mac: bool,
    /// Only a development build has one: `__KANGENTIC_DEV__`.
    pub dev: Option<DevBuild>,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// The app, as what is around the screens sees it. A clone is the same one.
#[derive(Clone)]
pub struct LayoutApp(Rc<LayoutParts>);

impl PartialEq for LayoutApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for LayoutApp {
    type Target = LayoutParts;

    fn deref(&self) -> &LayoutParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_layout_app_provider(app: impl FnOnce() -> LayoutApp) -> LayoutApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_layout_app() -> LayoutApp {
    use_context::<LayoutApp>()
}

impl LayoutApp {
    #[must_use]
    pub fn new(parts: LayoutParts) -> Self {
        Self(Rc::new(parts))
    }

    /// The time now, for a text that is drawn.
    #[must_use]
    pub fn local_time(&self) -> LocalTime {
        LocalTime::at(self.clock.now() as f64)
    }
}

/// What a development build has besides.
pub struct DevBuild {
    pub restart: Rc<dyn RestartRequests>,
    /// The task a preview shows: `window.electronAPI.dev.previewTaskTitle`.
    pub preview_task_title: Option<String>,
}

/// The restart of a development build, whatever host it has.
pub trait RestartRequests {
    /// Sets what asks before a restart, until what comes back is dropped.
    fn set_requester(&self, requester: Box<dyn Fn()>) -> Registration;
    /// Restarts now, and says so when it could not.
    fn perform(&self) -> LocalBoxFuture<'static, ()>;
}

impl<Host: DevRestartHost + 'static> RestartRequests for DevRestart<Host> {
    fn set_requester(&self, requester: Box<dyn Fn()>) -> Registration {
        self.set_dev_restart_requester(requester)
    }

    fn perform(&self) -> LocalBoxFuture<'static, ()> {
        let restart = self.clone();
        async move { restart.perform_dev_restart().await }.boxed_local()
    }
}

/// What the checklist for a new project knows to be done: what `useOnboardingProgress` gives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the original's answer")]
pub struct OnboardingProgress {
    pub defaults_chosen: bool,
    pub board_shaped: bool,
    pub task_created: bool,
    pub dragged_to_auto_spawn_lane: bool,
    pub task_detail_opened: bool,
}

impl OnboardingProgress {
    #[must_use]
    pub const fn is_done(&self, step: OnboardingStepKey) -> bool {
        match step {
            OnboardingStepKey::DefaultsChosen => self.defaults_chosen,
            OnboardingStepKey::BoardShaped => self.board_shaped,
            OnboardingStepKey::TaskCreated => self.task_created,
            OnboardingStepKey::DraggedToAutoSpawnLane => self.dragged_to_auto_spawn_lane,
            OnboardingStepKey::TaskDetailOpened => self.task_detail_opened,
        }
    }

    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.defaults_chosen
            && self.board_shaped
            && self.task_created
            && self.dragged_to_auto_spawn_lane
            && self.task_detail_opened
    }
}

/// What the search over all projects gives the layout: `useSearchPalette`.
#[derive(Clone, Copy, PartialEq)]
pub struct SearchPalette {
    pub is_open: bool,
    pub open: Callback<()>,
    pub close: Callback<()>,
}

/// The list of projects beside the board, and the edge that sizes it: `useSidebarResize`.
#[derive(Clone, Copy, PartialEq)]
pub struct SidebarResize {
    pub is_open: bool,
    /// In pixels, when it is open.
    pub width: f64,
    pub is_resizing: bool,
    /// False for the first frame, which moves nothing.
    pub is_ready: bool,
    pub toggle: Callback<()>,
    pub on_resize_start: Callback<MouseEvent>,
}

/// What the terminal panel is given: the properties of `TerminalPanel`.
#[derive(Clone, Copy, PartialEq)]
pub struct TerminalPanelView {
    pub is_collapsed: bool,
    /// Whether the terminal is in the page at all.
    pub shows_content: bool,
    pub on_toggle_collapse: Callback<()>,
}

/// The components, hooks and functions of other crates. `open` in `Cargo.toml` names each original of the ones
/// that are not here yet.
///
/// One named `use_` is a hook. One with a body is that of a crate that is here. A page that shows this crate by
/// itself puts something smaller in its place.
pub trait Elsewhere {
    /// The time in milliseconds since 1970, which moves every `tick_ms`: `useNow`.
    fn use_now(&self, tick_ms: u32) -> f64;

    /// `<VersionTag>`: a version beside a name.
    fn version_tag(&self, version: &str, test_id: &'static str) -> Element;

    // The app rail.

    /// `useCommandTerminalControl`
    fn use_command_terminal_control(&self, is_panel_open: bool) -> CommandTerminalControl;
    /// `<CommandTerminalControlMark>`
    fn command_terminal_control_mark(
        &self,
        control: &CommandTerminalControl,
        size: f64,
        test_id_prefix: &'static str,
    ) -> Element;
    /// `<UpdateStateIcon>`
    fn update_state_icon(&self, phase: UpdatePhase, size: f64) -> Element;
    /// `updateNeedsAttention`
    fn update_needs_attention(&self, phase: UpdatePhase) -> bool;
    /// `useUpdateStateTip`
    fn use_update_state_tip(&self, status: &UpdateStatus) -> String;
    /// `warmStatsDashboard`. The port has the dashboard from the start, so there is nothing to load.
    fn warm_stats_dashboard(&self) {}
    /// `warmKnowledgeGraph`
    fn warm_knowledge_graph(&self);

    // The welcome screen.

    /// `<OverseerMascot>`
    fn overseer_mascot(
        &self,
        scale: f64,
        intro: &'static str,
        sequence: &'static str,
        class: &'static str,
    ) -> Element;

    // What the layout calls once and gets nothing from.

    /// `useCloseCommandWindowOnRemoval`
    fn use_close_command_window_on_removal(&self);
    /// `useViewToggle`
    fn use_view_toggle(&self);
    /// `useRemoteDetailOwnersSync`
    fn use_remote_detail_owners_sync(&self);
    /// `useArtifactsSettingsRequests`
    fn use_artifacts_settings_requests(&self);
    /// `useSshHostsSync`
    fn use_ssh_hosts_sync(&self);
    /// `useMonitorDetailOwnership`
    fn use_monitor_detail_ownership(&self);
    /// `useWorkflowsDetailOwnership`
    fn use_workflows_detail_ownership(&self);
    /// `warmStatsDashboardOnIdle`
    fn warm_stats_dashboard_on_idle(&self) {}

    // What the layout holds.

    /// `useSearchPalette`. `on_plain_find_key` gives whether it took the key, and reads no signal.
    fn use_search_palette(&self, on_plain_find_key: Rc<dyn Fn() -> bool>) -> SearchPalette;
    /// `useSidebarResize`, with `sidebarVisible` and `sidebar.width` of the settings.
    fn use_sidebar_resize(&self, is_visible: bool, saved_width: f64) -> SidebarResize;
    /// `useOnboardingProgress`
    fn use_onboarding_progress(&self) -> OnboardingProgress;
    /// The `startStep` of `useWalkthroughActivation`.
    fn use_start_walkthrough_step(&self) -> Callback<OnboardingStepKey>;
    /// `opensDialog` of a step in `WALKTHROUGH_STEPS`.
    fn walkthrough_step_opens_dialog(&self, step: OnboardingStepKey) -> bool;
    /// `resolveNextStep`: the first step after this one that is not done, or else the first before it.
    fn next_walkthrough_step(
        &self,
        progress: &OnboardingProgress,
        after: OnboardingStepKey,
    ) -> Option<OnboardingStepKey>;

    /// Whether the form of a new task is on the page. The board holds that, so the original looks for the form.
    fn is_new_task_dialog_open(&self) -> bool {
        document().is_some_and(|page| {
            let form = page.query_selector("[data-testid=\"new-task-dialog\"]");
            form.is_ok_and(|form| form.is_some())
        })
    }

    // What the layout draws.

    /// `<ProjectSidebar>`
    fn project_sidebar(&self, on_toggle: Callback<()>) -> Element;
    /// `<TerminalPanel>`
    fn terminal_panel(&self, view: TerminalPanelView) -> Element;
    /// `<MonitorPage>`
    fn monitor_page(&self) -> Element;
    /// `<KnowledgeGraphPage>`
    fn knowledge_graph_page(&self) -> Element;
    /// `<WorkflowsPage>`
    fn workflows_page(&self) -> Element;
    /// `<UpdatesPage>`
    fn updates_page(&self) -> Element;
    /// `<CommandTerminalLayer>`
    fn command_terminal_layer(&self, on_hide: Callback<()>) -> Element;
    /// `<CommandTerminalBrowserBridge>`
    fn command_terminal_browser_bridge(&self) -> Element;
    /// `<CommandTerminalBrowserHost>`
    fn command_terminal_browser_host(&self) -> Element;
    /// `<SearchPalette>`
    fn search_palette(&self, on_close: Callback<()>) -> Element;
    /// `<WelcomeChecklistDialog>`
    fn welcome_checklist_dialog(&self) -> Element;
    /// `<WalkthroughLayer>`
    fn walkthrough_layer(&self) -> Element;
    /// `<LanguageSuggestion>`
    fn language_suggestion(&self) -> Element;
    /// `<WindowDictation>`
    fn window_dictation(&self) -> Element;

    fn view_toggle(
        &self,
        on_launch_prompt: Callback<PromptLaunch>,
        on_toggle_command_terminal: Callback<()>,
        is_command_terminal_open: bool,
    ) -> Element {
        rsx! {
            ViewToggle {
                onlaunchprompt: on_launch_prompt,
                ontogglecommandterminal: on_toggle_command_terminal,
                command_terminal_open: is_command_terminal_open,
            }
        }
    }

    fn host_degraded_strip(&self, project: Shared<Project>) -> Element {
        rsx! {
            HostDegradedStrip { project }
        }
    }

    fn kanban_board(&self) -> Element {
        rsx! {
            KanbanBoard {}
        }
    }

    fn backlog_view(&self) -> Element {
        rsx! {
            BacklogView {}
        }
    }

    fn backlog_dialogs(&self) -> Element {
        rsx! {
            BacklogDialogs {}
        }
    }

    fn stats_page(&self) -> Element {
        rsx! {
            StatsPage {}
        }
    }

    fn settings_panel(&self) -> Element {
        rsx! {
            SettingsPanel {}
        }
    }

    fn project_path_missing_dialog(&self) -> Element {
        rsx! {
            ProjectPathMissingDialog {}
        }
    }

    fn add_project_dialogs(&self) -> Element {
        rsx! {
            AddProjectDialogs {}
        }
    }

    fn leftover_processes_dialog(&self) -> Element {
        rsx! {
            LeftoverProcessesDialog {}
        }
    }

    fn window_layer(&self) -> Element {
        rsx! {
            WindowLayer {}
        }
    }
}
