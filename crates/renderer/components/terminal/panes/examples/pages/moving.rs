//! What the board's app has of other crates, at a time that goes on when a walk says so.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_shared_content::board::prompts::BoardPrompt;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigBacklogPriority, ColumnAutomation, ImportSource, Number,
    PRMergeReadiness, PRState, Swimlane, Task, WorkflowViewLink, WorkflowViewTask,
};
use kangentic_ui_board::open::{
    BoardOthers, CommandTerminalControl, CompletedTab, QueuedPlace, WorkflowCardStrip,
};
use kangentic_ui_common::outside::{
    LinkOpener, Outside, PrCardLook, PrPillFit, PrPillForm, PrPillLook, TerminalColors,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::page::Timeout;
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::AutomationCounts;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use serde_json::json;

use super::asks::PageTime;
use super::board::main_process::MainProcess;

/// What the shared components ask of the board's app, with the colors of a terminal from the settings.
pub struct TerminalOutside {
    pub board: Rc<dyn Outside>,
    pub configs: Configs,
}

macro_rules! of_the_app {
    ($(fn $name:ident($($argument:ident: $kind:ty),* $(,)?) -> $answer:ty;)*) => {
        $(fn $name(&self, $($argument: $kind),*) -> $answer {
            self.board.$name($($argument),*)
        })*
    };
}

impl Outside for TerminalOutside {
    fn terminal_colors(&self) -> TerminalColors {
        let default = self.board.terminal_colors();
        let colors = self.configs.get().config.terminal.colors.clone();
        let or = |color: Option<String>, default| {
            color.filter(|color| !color.is_empty()).unwrap_or(default)
        };
        TerminalColors {
            background: or(colors.background, default.background),
            foreground: or(colors.foreground, default.foreground),
        }
    }

    of_the_app! {
        fn priorities() -> Vec<AppConfigBacklogPriority>;
        fn label_colors() -> IndexMap<String, String>;
        fn all_existing_labels() -> Vec<String>;
        fn icon_catalog() -> Rc<dyn IconCatalogSource>;
        fn place_popover(
            trigger: &web_sys::Element,
            popover: &web_sys::Element,
            options: PopoverOptions,
        ) -> PopoverPlacement;
        fn use_link_opener(task_id: Option<&str>) -> LinkOpener;
        fn pr_state_label(state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> String;
        fn pr_merge_readiness_tooltip(
            state: Option<PRState>,
            readiness: Option<PRMergeReadiness>,
        ) -> Option<String>;
        fn pr_pill(state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrPillLook;
        fn pr_card(state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrCardLook;
        fn choose_pr_pill_form(fit: PrPillFit) -> PrPillForm;
        fn agent_list() -> Vec<AgentDetectionInfo>;
        fn current_project_id() -> Option<String>;
    }
}

pub struct MovingOthers {
    /// The page is a window of its own, with no board.
    pub is_pop_out: bool,
    pub board: Rc<dyn BoardOthers>,
    pub main: Rc<MainProcess>,
    pub time: Rc<PageTime>,
}

macro_rules! of_the_board {
    ($(fn $name:ident($($argument:ident: $kind:ty),* $(,)?) $(-> $answer:ty)?;)*) => {
        $(fn $name(&self, $($argument: $kind),*) $(-> $answer)? {
            self.board.$name($($argument),*)
        })*
    };
}

impl BoardOthers for MovingOthers {
    fn local_time(&self) -> LocalTime {
        self.time.here()
    }

    fn is_pop_out_window(&self) -> bool {
        self.is_pop_out
    }

    fn use_now(&self, tick_ms: u32, is_on: bool) -> f64 {
        let time = self.time.clone();
        let mut now = use_signal(|| time.here().now);
        let mut turn = use_signal(|| 0_u32);
        // Each turn sets the next timer, also when the time is held and did not go on.
        use_effect_on((is_on, turn()), move |(is_on, _)| {
            let time = time.clone();
            let delay = i32::try_from(tick_ms).unwrap_or(i32::MAX);
            let next = is_on.then(|| {
                Timeout::new(delay, move || {
                    now.set(time.here().now);
                    turn += 1;
                })
            });
            next.flatten()
        });
        now()
    }

    fn reveal_task(&self, project_id: &str, task_id: &str) {
        self.main
            .tell("monitor.revealTask", json!([project_id, task_id]));
    }

    of_the_board! {
        fn use_queue_place(session_id: Option<&str>) -> Option<QueuedPlace>;
        fn use_project_board_prompts(project_path: Option<&str>, is_on: bool) -> Rc<Vec<BoardPrompt>>;
        fn artifacts_card_chip(task: Shared<Task>, test_id: &'static str) -> Element;
        fn workflow_card_strip(strip: WorkflowCardStrip) -> Element;
        fn workflow_glyph(color_slot: Number) -> Element;
        fn workflow_strip_label(icon: Element, label: String, class: &'static str) -> Element;
        fn workflow_color(color_slot: Number) -> String;
        fn can_block(task: &WorkflowViewTask) -> bool;
        fn can_wait(task: &WorkflowViewTask) -> bool;
        fn transitive_reduction(keys: &[String], links: &[WorkflowViewLink]) -> Vec<WorkflowViewLink>;
        fn current_workflow_origin() -> Option<WorkflowOrigin>;
        fn priorities_popover(collapse: ToolbarControlCollapse, label_hidden: bool) -> Element;
        fn labels_popover(collapse: ToolbarControlCollapse, label_hidden: bool) -> Element;
        fn import_popover(
            onopen: EventHandler<ImportSource>,
            collapse: ToolbarControlCollapse,
            label_hidden: bool,
        ) -> Element;
        fn use_command_terminal_control(panel_open: bool) -> CommandTerminalControl;
        fn command_terminal_control_mark(
            control: &CommandTerminalControl,
            size: f64,
            test_id_prefix: &'static str,
        ) -> Element;
        fn open_completed_task(task_id: &str, tab: CompletedTab);
        fn resync_board_after_monitor_write(project_id: &str);
        fn task_changes_dialog(task: Shared<Task>, onclose: EventHandler<()>) -> Element;
        fn new_task_dialog(swimlane_id: &str, onclose: EventHandler<()>) -> Element;
        fn completed_tasks_dialog(onclose: EventHandler<()>) -> Element;
        fn board_manager_dialog(initial_id: Option<&str>, onclose: EventHandler<()>) -> Element;
        fn runnable_automation_counts(
            automations: &[&ColumnAutomation],
            swimlane: &Swimlane,
            reports_turn_end: Option<bool>,
            reports_user_messages: Option<bool>,
        ) -> AutomationCounts;
    }
}
