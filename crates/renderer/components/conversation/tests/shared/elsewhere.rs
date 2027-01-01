//! What other crates give the layout. The small parts are drawn as the originals draw them. A whole screen is its
//! name and what it is given, as its stand-in in `fixtures/stand-ins/` writes it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OnboardingStepKey, Project, UpdatePhase, UpdateStatus};
use kangentic_ui_board::open::CommandTerminalControl;
use kangentic_ui_board::toolbar::prompts_button::PromptLaunch;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_conversation::app::{
    Elsewhere, LayoutApp, OnboardingProgress, SearchPalette, SidebarResize, TerminalPanelView,
};
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CLOUD_BACKUP, CLOUD_CHECK, CLOUD_DOWNLOAD, CLOUD_EXCLAMATION_POINT, LOADER_CIRCLE,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::sessions::{CommandTerminalTone, select_command_terminal_summary};
use serde::Deserialize;
use serde_json::{Value, json};

/// What the hooks of other crates answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answers {
    pub is_search_open: bool,
    pub sidebar: Sidebar,
    pub progress: OnboardingProgress,
    /// Whether the form of a new task is on the page.
    pub is_form_open: bool,
    /// The frames of the mascot, each with the address of its picture.
    pub mascot_frames: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sidebar {
    pub open: bool,
    pub width: f64,
    pub is_resizing: bool,
    pub ready: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            open: true,
            width: 224.0,
            is_resizing: false,
            ready: true,
        }
    }
}

#[derive(Default)]
pub struct FakeElsewhere {
    pub now: Cell<f64>,
    pub answers: Live<Answers>,
    /// What was started and not drawn.
    pub done: RefCell<Vec<&'static str>>,
    pub app: RefCell<Option<LayoutApp>>,
    /// What the button of the toolbar does.
    pub toggle_command_terminal: Cell<Option<Callback<()>>>,
    pub launch_prompt: Cell<Option<Callback<PromptLaunch>>>,
    pub hide_command_terminal: Cell<Option<Callback<()>>>,
    pub close_search: Cell<Option<Callback<()>>>,
    /// What the key to find does first. It tells whether that was all.
    pub find_on_board: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    /// Whether the sidebar shows, and its saved width.
    pub saved_sidebar: Cell<(bool, f64)>,
}

impl FakeElsewhere {
    pub fn answer(&self, change: impl FnOnce(&mut Answers)) {
        self.answers.set(|answers| change(&mut answers.0));
    }

    fn app(&self) -> LayoutApp {
        self.app.borrow().clone().unwrap()
    }

    fn does(&self, name: &'static str) {
        self.done.borrow_mut().push(name);
    }
}

/// A part of another crate.
fn part(name: &'static str, given: &Value) -> Element {
    rsx! {
        div { "data-part": name, "data-given": "{given}" }
    }
}

fn empty_part(name: &'static str) -> Element {
    part(name, &json!({}))
}

const STEPS: [OnboardingStepKey; 5] = [
    OnboardingStepKey::DefaultsChosen,
    OnboardingStepKey::BoardShaped,
    OnboardingStepKey::TaskCreated,
    OnboardingStepKey::DraggedToAutoSpawnLane,
    OnboardingStepKey::TaskDetailOpened,
];

impl Elsewhere for FakeElsewhere {
    fn is_new_task_dialog_open(&self) -> bool {
        self.answers.get().0.is_form_open
    }

    fn use_now(&self, _: u32) -> f64 {
        self.now.get()
    }

    fn version_tag(&self, version: &str, test_id: &'static str) -> Element {
        rsx! {
            span {
                class: "flex-shrink-0 rounded bg-fg/[0.07] px-1 text-[11px] text-fg-muted",
                "data-testid": test_id,
                "{version}"
            }
        }
    }

    fn use_command_terminal_control(&self, is_panel_open: bool) -> CommandTerminalControl {
        let app = self.app();
        let project_id = use_store(app.projects.store(), |projects| {
            projects
                .current_project
                .as_ref()
                .map(|project| project.id.clone())
        });
        let (tone, count, opening) = use_store(app.sessions.store(), move |state| {
            let summary = select_command_terminal_summary(
                &state.sessions,
                &state.session_activity,
                project_id.as_deref(),
            );
            (summary.tone, summary.count, state.command_bar_opening)
        });
        let tip = match (opening, is_panel_open, count, tone) {
            (true, ..) => t!("Resuming terminals..."),
            (_, true, ..) => t!("Hide Command Terminal"),
            (_, _, 0, _) => t!("No terminals running"),
            (.., CommandTerminalTone::Thinking) => t!(
                "{count, plural, one {# Command Terminal running (working)} other {# Command Terminals running (working)}}",
                count = count
            ),
            (.., CommandTerminalTone::Idle) => t!(
                "{count, plural, one {# Command Terminal running (needs you)} other {# Command Terminals running (needs you)}}",
                count = count
            ),
            (.., CommandTerminalTone::Rest) => t!(
                "{count, plural, one {# Command Terminal running (resting)} other {# Command Terminals running (resting)}}",
                count = count
            ),
        };
        CommandTerminalControl {
            tone,
            count,
            opening,
            tip,
            keys: (!is_panel_open && !opening).then(|| "commandBar.toggle".to_owned()),
        }
    }

    fn command_terminal_control_mark(
        &self,
        control: &CommandTerminalControl,
        size: f64,
        test_id_prefix: &'static str,
    ) -> Element {
        let (mark, tone, class) = match control.tone {
            CommandTerminalTone::Thinking => {
                (ActivityMarkName::TerminalWorking, "thinking", "text-active")
            }
            CommandTerminalTone::Idle => (ActivityMarkName::TerminalIdle, "idle", "text-attention"),
            CommandTerminalTone::Rest => (ActivityMarkName::TerminalIdle, "rest", ""),
        };
        rsx! {
            IconSlot { size, class: "shrink-0",
                if control.opening {
                    Icon {
                        icon: LOADER_CIRCLE,
                        size: size - 2.0,
                        class: "animate-spin",
                        "data-testid": "{test_id_prefix}-opening",
                    }
                } else {
                    ActivityMark {
                        mark,
                        size,
                        class,
                        "data-testid": "{test_id_prefix}-icon",
                        "data-activity": tone,
                        "data-plus": "false",
                    }
                }
            }
        }
    }

    fn update_state_icon(&self, phase: UpdatePhase, size: f64) -> Element {
        let (icon, class) = match phase {
            UpdatePhase::Checking => (CLOUD_BACKUP, "animate-pulse"),
            UpdatePhase::Downloading => (CLOUD_DOWNLOAD, ""),
            phase if self.update_needs_attention(phase) => (CLOUD_EXCLAMATION_POINT, ""),
            _ => (CLOUD_CHECK, ""),
        };
        rsx! {
            Icon { icon, size, class }
        }
    }

    fn update_needs_attention(&self, phase: UpdatePhase) -> bool {
        matches!(
            phase,
            UpdatePhase::Ready | UpdatePhase::Waiting | UpdatePhase::Blocked
        )
    }

    fn use_update_state_tip(&self, status: &UpdateStatus) -> String {
        let version = status.version.as_deref().unwrap_or_default();
        match status.phase {
            UpdatePhase::Checking => t!("Checking for updates"),
            UpdatePhase::Downloading => t!("Downloading version {version}", version = version),
            UpdatePhase::Ready => t!("Version {version} is ready to install", version = version),
            UpdatePhase::Waiting => t!(
                "Restarts into version {version} once agents finish",
                version = version
            ),
            UpdatePhase::Blocked => t!("This install cannot update itself"),
            UpdatePhase::UpToDate => t!("Kangentic is up to date"),
            _ if status.supported => t!("Release notes and updates"),
            _ => t!("This build does not update itself"),
        }
    }

    fn warm_stats_dashboard(&self) {
        self.does("warmStatsDashboard");
    }

    fn warm_knowledge_graph(&self) {
        self.does("warmKnowledgeGraph");
    }

    fn overseer_mascot(
        &self,
        scale: f64,
        intro: &'static str,
        sequence: &'static str,
        class: &'static str,
    ) -> Element {
        rsx! {
            Mascot {
                frames: self.answers.get().0.mascot_frames.clone(),
                scale,
                intro,
                sequence,
                class,
            }
        }
    }

    fn use_close_command_window_on_removal(&self) {}
    fn use_view_toggle(&self) {}
    fn use_remote_detail_owners_sync(&self) {}
    fn use_artifacts_settings_requests(&self) {}
    fn use_ssh_hosts_sync(&self) {}
    fn use_monitor_detail_ownership(&self) {}
    fn use_workflows_detail_ownership(&self) {}

    fn warm_stats_dashboard_on_idle(&self) {
        self.does("warmStatsDashboardOnIdle");
    }

    fn use_search_palette(&self, find_on_board: Rc<dyn Fn() -> bool>) -> SearchPalette {
        self.find_on_board.replace(Some(find_on_board));
        let answers = self.answers.clone();
        let is_open = use_live(&answers).is_search_open;
        let opens = answers.clone();
        SearchPalette {
            is_open,
            open: use_callback(move |()| {
                opens.set(|answers| answers.0.is_search_open = true);
            }),
            close: use_callback(move |()| {
                answers.set(|answers| answers.0.is_search_open = false);
            }),
        }
    }

    fn use_sidebar_resize(&self, is_visible: bool, width: f64) -> SidebarResize {
        self.saved_sidebar.set((is_visible, width));
        let answers = self.answers.clone();
        let sidebar = use_live(&answers).sidebar;
        SidebarResize {
            is_open: sidebar.open,
            width: sidebar.width,
            is_resizing: sidebar.is_resizing,
            is_ready: sidebar.ready,
            toggle: use_callback(move |()| {
                answers.set(|answers| answers.0.sidebar.open = !answers.0.sidebar.open);
            }),
            on_resize_start: use_callback(|_| {}),
        }
    }

    fn use_onboarding_progress(&self) -> OnboardingProgress {
        use_live(&self.answers).progress
    }

    fn use_start_walkthrough_step(&self) -> Callback<OnboardingStepKey> {
        let configs = self.app().configs.clone();
        use_callback(move |step| {
            configs.set(|config| config.set_walkthrough_step(Some(step)));
        })
    }

    fn walkthrough_step_opens_dialog(&self, step: OnboardingStepKey) -> bool {
        !matches!(
            step,
            OnboardingStepKey::DraggedToAutoSpawnLane | OnboardingStepKey::TaskDetailOpened
        )
    }

    fn next_walkthrough_step(
        &self,
        progress: &OnboardingProgress,
        after: OnboardingStepKey,
    ) -> Option<OnboardingStepKey> {
        let at = STEPS.iter().position(|step| *step == after).unwrap();
        let (before, later) = STEPS.split_at(at + 1);
        let mut steps = later.iter().chain(before);
        steps.find(|step| !progress.is_done(**step)).copied()
    }

    fn project_sidebar(&self, _: Callback<()>) -> Element {
        empty_part("ProjectSidebar")
    }

    fn backlog_view(&self) -> Element {
        empty_part("BacklogView")
    }

    fn backlog_dialogs(&self) -> Element {
        empty_part("BacklogDialogs")
    }

    fn terminal_panel(&self, view: TerminalPanelView) -> Element {
        let given = json!({ "collapsed": view.is_collapsed, "showContent": view.shows_content });
        part("TerminalPanel", &given)
    }

    fn stats_page(&self) -> Element {
        empty_part("StatsPage")
    }

    fn monitor_page(&self) -> Element {
        empty_part("MonitorPage")
    }

    fn knowledge_graph_page(&self) -> Element {
        empty_part("KnowledgeGraphPage")
    }

    fn workflows_page(&self) -> Element {
        empty_part("WorkflowsPage")
    }

    fn updates_page(&self) -> Element {
        empty_part("UpdatesPage")
    }

    fn settings_panel(&self) -> Element {
        empty_part("SettingsPanel")
    }

    fn command_terminal_layer(&self, hide: Callback<()>) -> Element {
        self.hide_command_terminal.set(Some(hide));
        empty_part("CommandTerminalLayer")
    }

    fn command_terminal_browser_bridge(&self) -> Element {
        empty_part("CommandTerminalBrowserBridge")
    }

    fn command_terminal_browser_host(&self) -> Element {
        empty_part("CommandTerminalBrowserHost")
    }

    fn search_palette(&self, close: Callback<()>) -> Element {
        self.close_search.set(Some(close));
        empty_part("SearchPalette")
    }

    fn welcome_checklist_dialog(&self) -> Element {
        empty_part("WelcomeChecklistDialog")
    }

    fn walkthrough_layer(&self) -> Element {
        empty_part("WalkthroughLayer")
    }

    fn language_suggestion(&self) -> Element {
        empty_part("LanguageSuggestion")
    }

    fn window_dictation(&self) -> Element {
        empty_part("WindowDictation")
    }

    fn view_toggle(
        &self,
        launch_prompt: Callback<PromptLaunch>,
        toggle_command_terminal: Callback<()>,
        is_command_terminal_open: bool,
    ) -> Element {
        self.toggle_command_terminal
            .set(Some(toggle_command_terminal));
        self.launch_prompt.set(Some(launch_prompt));
        let given = json!({ "commandTerminalOpen": is_command_terminal_open });
        part("ViewToggle", &given)
    }

    fn host_degraded_strip(&self, project: Shared<Project>) -> Element {
        part("HostDegradedStrip", &json!({ "project": project.id }))
    }

    fn kanban_board(&self) -> Element {
        empty_part("KanbanBoard")
    }

    fn project_path_missing_dialog(&self) -> Element {
        empty_part("ProjectPathMissingDialog")
    }

    fn add_project_dialogs(&self) -> Element {
        empty_part("AddProjectDialogs")
    }

    fn leftover_processes_dialog(&self) -> Element {
        empty_part("LeftoverProcessesDialog")
    }

    fn window_layer(&self) -> Element {
        empty_part("WindowLayer")
    }
}

/// `OverseerMascot`: it plays `intro` once, and goes on with `sequence`.
#[component]
fn Mascot(
    frames: Vec<(String, String)>,
    scale: f64,
    intro: &'static str,
    sequence: &'static str,
    class: &'static str,
) -> Element {
    let mut is_intro_over = use_signal(|| false);
    let plays = if is_intro_over() { sequence } else { intro };
    rsx! {
        div {
            class: "overseer overseer--{plays} {class}",
            role: "img",
            "aria-label": t!("Pixel-art Kangentic mascot"),
            style: "width:{scale * 18.0}px",
            onanimationend: move |_| is_intro_over.set(true),
            for (key , address) in frames {
                img {
                    key: "{key}",
                    src: "{address}",
                    alt: "",
                    "aria-hidden": "true",
                    draggable: "false",
                    class: "overseer-frame overseer-frame--{key} block w-full h-full",
                }
            }
        }
    }
}
