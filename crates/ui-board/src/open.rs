//! What crates own that are not ported yet. `open` in `Cargo.toml` lists them with their originals, and the task
//! that joins the screens gives the real ones.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::board::prompts::BoardPrompt;
use kangentic_shared_types::{
    ColumnAutomation, ImportSource, Number, Swimlane, Task, WorkflowBoardEnds, WorkflowRouteStep,
    WorkflowTaskPlace, WorkflowViewLink, WorkflowViewTask,
};
use kangentic_ui_common::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::AutomationCounts;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

/// The tab of a finished task's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletedTab {
    Conversation,
    Changes,
}

/// Where a session stands in a line for a slot: `QueuePlace`.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedPlace {
    /// Counted from 1.
    pub position: Number,
    /// The column whose limit it waits for. `None` is the limit of the whole app.
    pub column_name: Option<String>,
}

/// The properties of `WorkflowCardStrip` on a board card, whose current step is a bar.
#[derive(Clone, PartialEq)]
pub struct WorkflowCardStrip {
    pub leading: Element,
    pub steps: Rc<Vec<WorkflowRouteStep>>,
    pub ends: Rc<WorkflowBoardEnds>,
    pub place: WorkflowTaskPlace,
}

/// The properties of `CompletedTasksDialog`.
#[derive(Clone, PartialEq)]
pub struct CompletedTasksDialog {
    pub onclose: EventHandler<()>,
}

/// What `useCommandTerminalControl` says about the open project's Command Terminal.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandTerminalControl {
    pub tone: CommandTerminalTone,
    /// How many of its terminals run.
    pub count: usize,
    /// A press waits for terminals to come back after a restart.
    pub opening: bool,
    pub tip: String,
    /// The action whose shortcut the tip draws.
    pub keys: Option<String>,
}

/// The components, hooks and functions of other crates. One that reads a store reads its signal, so the component
/// that calls it is drawn again when the store changes. One named `use_` is a hook.
pub trait BoardOthers {
    /// The time now, with the zone and the language of the window.
    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }

    /// `useNow`: the time in milliseconds, which moves on every `tick_ms` while `is_on`.
    fn use_now(&self, tick_ms: u32, is_on: bool) -> f64;
    /// `useQueuePlace`
    fn use_queue_place(&self, session_id: Option<&str>) -> Option<QueuedPlace>;
    /// `useProjectBoardPrompts`
    fn use_project_board_prompts(&self, project_path: Option<&str>, is_on: bool) -> Rc<Vec<BoardPrompt>>;

    /// `isPopOutWindow`
    fn is_pop_out_window(&self) -> bool {
        false
    }

    /// `window.electronAPI.notifications.revealTask`: shows a task in the main window.
    fn reveal_task(&self, project_id: &str, task_id: &str);

    /// `ArtifactsCardChip`
    fn artifacts_card_chip(&self, task: Shared<Task>, test_id: &'static str) -> Element;

    /// `WorkflowCardStrip`
    fn workflow_card_strip(&self, strip: WorkflowCardStrip) -> Element;
    /// `WorkflowGlyph`
    fn workflow_glyph(&self, color_slot: Number) -> Element;
    /// `WorkflowStripLabel`
    fn workflow_strip_label(&self, icon: Element, label: String, class: &'static str) -> Element;
    /// `workflowColor`
    fn workflow_color(&self, color_slot: Number) -> String;
    /// `canBlock`: whether a task can be made to go before another.
    fn can_block(&self, task: &WorkflowViewTask) -> bool;
    /// `canWait`: whether a task can be made to wait for another.
    fn can_wait(&self, task: &WorkflowViewTask) -> bool;
    /// `transitiveReduction`: the links without those that others already say.
    fn transitive_reduction(&self, keys: &[String], links: &[WorkflowViewLink]) -> Vec<WorkflowViewLink>;
    /// `currentWorkflowOrigin`
    fn current_workflow_origin(&self) -> Option<WorkflowOrigin>;

    /// `PrioritiesPopover`
    fn priorities_popover(&self, collapse: ToolbarControlCollapse, label_hidden: bool) -> Element;
    /// `LabelsPopover`
    fn labels_popover(&self, collapse: ToolbarControlCollapse, label_hidden: bool) -> Element;
    /// `ImportPopover`. `onopen` takes the source whose dialog should open.
    fn import_popover(
        &self,
        onopen: EventHandler<ImportSource>,
        collapse: ToolbarControlCollapse,
        label_hidden: bool,
    ) -> Element;

    /// `useCommandTerminalControl`
    fn use_command_terminal_control(&self, panel_open: bool) -> CommandTerminalControl;
    /// `CommandTerminalControlMark`
    fn command_terminal_control_mark(
        &self,
        control: &CommandTerminalControl,
        size: f64,
        test_id_prefix: &'static str,
    ) -> Element;

    /// `openCompletedTask`
    fn open_completed_task(&self, task_id: &str, tab: CompletedTab);
    /// `resyncBoardAfterMonitorWrite`
    fn resync_board_after_monitor_write(&self, project_id: &str);

    /// `TaskChangesDialog`
    fn task_changes_dialog(&self, task: Shared<Task>, onclose: EventHandler<()>) -> Element;
    /// `NewTaskDialog`
    fn new_task_dialog(&self, swimlane_id: &str, onclose: EventHandler<()>) -> Element;
    /// `CompletedTasksDialog`
    fn completed_tasks_dialog(&self, dialog: CompletedTasksDialog) -> Element;
    /// `BoardManagerDialog`
    fn board_manager_dialog(&self, initial_id: Option<&str>, onclose: EventHandler<()>) -> Element;

    /// `runnableAutomationCounts` over `toDraft` of each: how many automations of a column can run with its agent.
    fn runnable_automation_counts(
        &self,
        automations: &[&ColumnAutomation],
        swimlane: &Swimlane,
        reports_turn_end: Option<bool>,
        reports_user_messages: Option<bool>,
    ) -> AutomationCounts;
}
