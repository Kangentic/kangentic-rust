//! What the board asks of the other screens.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::automations::manifest::AutomationColumnFacts;
use kangentic_shared_content::board::prompts::BoardPrompt;
use kangentic_shared_types::{
    ColumnAutomation, ImportSource, Number, OrUnknown, Swimlane, Task, WorkflowViewLink,
    WorkflowViewTask,
};
use kangentic_ui_app::hooks::use_now::use_now;
use kangentic_ui_app::hooks::use_project_board_prompts::use_project_board_prompts;
use kangentic_ui_app::hooks::use_queue_place::{HeldQueuePlace, use_queue_place};
use kangentic_ui_artifacts::artifacts::artifacts_chip::ArtifactsCardChip;
use kangentic_ui_backlog::import::import_popover::ImportPopover;
use kangentic_ui_backlog::manage_labels::labels_popover::LabelsPopover;
use kangentic_ui_backlog::manage_labels::priorities_popover::PrioritiesPopover;
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_board::open::{
    BoardOthers, CommandTerminalControl, CompletedTab, QueuedPlace, WorkflowCardStrip,
};
use kangentic_ui_board_manager::automation::automation_drafts::{
    runnable_automation_counts, to_draft,
};
use kangentic_ui_board_manager::board_manager_dialog::BoardManagerDialog;
use kangentic_ui_command_bar::use_command_terminal_control::{
    CommandTerminalControlMark, use_command_terminal_control,
};
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_completed_tasks::completed_tasks_dialog::CompletedTasksDialog;
use kangentic_ui_dialogs::new_task_dialog::{NewTaskDialog, use_close_form};
use kangentic_ui_dialogs::task_changes_dialog::TaskChangesDialog;
use kangentic_ui_pop_out::read_descriptor::is_pop_out_window;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::AutomationCounts;
use kangentic_ui_stores_board::sessions::CompletedTab as Tab;
use kangentic_ui_task_detail::opening::open_completed_task::open_completed_task;
use kangentic_ui_terminal::monitor::resync_board_after_monitor_write::resync_board_after_monitor_write;
use kangentic_ui_workflows::canvas::workflow_graph::{can_block, can_wait, workflow_color};
use kangentic_ui_workflows::canvas::workflow_layout::transitive_reduction;
use kangentic_ui_workflows::progress::workflow_strip::{
    CurrentStepStyle, WorkflowCardStrip as StripOfCard, WorkflowGlyph, WorkflowStripLabel,
};
use kangentic_ui_workflows::workflow_origin::current_workflow_origin;
use kangentic_window_api::messages::monitor::RevealTask;

use crate::screen::app::Links;

/// The form asks before it throws away what was typed, however it is closed.
#[component]
fn NewTask(swimlane_id: String, onclose: EventHandler<()>) -> Element {
    let close = use_close_form(move || onclose.call(()));
    let page = use_board_page();
    use_hook(|| page.ready_base_branch(None));
    rsx! {
        NewTaskDialog { swimlane_id, onclose: close }
    }
}

impl BoardOthers for Links {
    fn use_now(&self, tick_ms: u32, is_on: bool) -> f64 {
        use_now(tick_ms, is_on) as f64
    }

    fn use_queue_place(&self, session_id: Option<&str>) -> Option<QueuedPlace> {
        let (position, column_name) = match use_queue_place(session_id)? {
            HeldQueuePlace::Column { position, line, .. } => (position, Some(line.column_name)),
            HeldQueuePlace::Global { position, .. } => (position, None),
        };
        Some(QueuedPlace {
            position: Number::from(position as f64),
            column_name,
        })
    }

    fn use_project_board_prompts(
        &self,
        project_path: Option<&str>,
        is_on: bool,
    ) -> Rc<Vec<BoardPrompt>> {
        Rc::new(use_project_board_prompts(project_path, is_on))
    }

    fn is_pop_out_window(&self) -> bool {
        is_pop_out_window(&*self.app().page)
    }

    fn reveal_task(&self, project_id: &str, task_id: &str) {
        drop(self.app().frame.ask(RevealTask {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
        }));
    }

    fn artifacts_card_chip(&self, task: Shared<Task>, test_id: &'static str) -> Element {
        rsx! { ArtifactsCardChip { task, test_id } }
    }

    fn workflow_card_strip(&self, strip: WorkflowCardStrip) -> Element {
        rsx! {
            StripOfCard {
                leading: Some(strip.leading),
                steps: strip.steps,
                ends: Some(strip.ends),
                place: strip.place,
                current_step: CurrentStepStyle::Bar,
            }
        }
    }

    fn workflow_glyph(&self, color_slot: Number) -> Element {
        rsx! {
            WorkflowGlyph { color_slot }
        }
    }

    fn workflow_strip_label(&self, icon: Element, label: String, class: &'static str) -> Element {
        rsx! {
            WorkflowStripLabel { icon, label, class }
        }
    }

    fn workflow_color(&self, color_slot: Number) -> String {
        workflow_color(color_slot)
    }

    fn can_block(&self, task: &WorkflowViewTask) -> bool {
        can_block(task)
    }

    fn can_wait(&self, task: &WorkflowViewTask) -> bool {
        can_wait(task)
    }

    fn transitive_reduction(
        &self,
        keys: &[String],
        links: &[WorkflowViewLink],
    ) -> Vec<WorkflowViewLink> {
        transitive_reduction(keys, links)
    }

    fn current_workflow_origin(&self) -> Option<WorkflowOrigin> {
        current_workflow_origin(&self.app().workflows)
    }

    fn priorities_popover(&self, collapse: ToolbarControlCollapse, label_hidden: bool) -> Element {
        rsx! { PrioritiesPopover { collapse, label_hidden } }
    }

    fn labels_popover(&self, collapse: ToolbarControlCollapse, label_hidden: bool) -> Element {
        rsx! { LabelsPopover { collapse, label_hidden } }
    }

    fn import_popover(
        &self,
        onopen: EventHandler<ImportSource>,
        collapse: ToolbarControlCollapse,
        label_hidden: bool,
    ) -> Element {
        let open_import_dialog = move |source| onopen.call(source);
        rsx! { ImportPopover { open_import_dialog, collapse, label_hidden } }
    }

    fn use_command_terminal_control(&self, panel_open: bool) -> CommandTerminalControl {
        use_command_terminal_control(panel_open)
    }

    fn command_terminal_control_mark(
        &self,
        control: &CommandTerminalControl,
        size: f64,
        test_id_prefix: &'static str,
    ) -> Element {
        rsx! {
            CommandTerminalControlMark { control: control.clone(), size, test_id_prefix }
        }
    }

    fn open_completed_task(&self, task_id: &str, tab: CompletedTab) {
        let tab = match tab {
            CompletedTab::Conversation => Tab::Conversation,
            CompletedTab::Changes => Tab::Changes,
        };
        open_completed_task(&self.app().detail, task_id, tab);
    }

    fn resync_board_after_monitor_write(&self, project_id: &str) {
        resync_board_after_monitor_write(&self.app().board, project_id);
    }

    fn task_changes_dialog(&self, task: Shared<Task>, onclose: EventHandler<()>) -> Element {
        rsx! { TaskChangesDialog { task, onclose } }
    }

    fn new_task_dialog(&self, swimlane_id: &str, onclose: EventHandler<()>) -> Element {
        rsx! { NewTask { swimlane_id, onclose } }
    }

    fn completed_tasks_dialog(&self, onclose: EventHandler<()>) -> Element {
        rsx! { CompletedTasksDialog { onclose } }
    }

    fn board_manager_dialog(&self, initial_id: Option<&str>, onclose: EventHandler<()>) -> Element {
        rsx! {
            BoardManagerDialog { initial_column_id: initial_id.map(str::to_owned), onclose }
        }
    }

    fn runnable_automation_counts(
        &self,
        automations: &[&ColumnAutomation],
        lane: &Swimlane,
        reports_turn_end: Option<bool>,
        reports_user_messages: Option<bool>,
    ) -> AutomationCounts {
        let drafts: Vec<_> = automations.iter().filter_map(|row| to_draft(row)).collect();
        runnable_automation_counts(
            &drafts,
            &AutomationColumnFacts {
                auto_spawn: lane.auto_spawn,
                role: lane.role.as_ref().and_then(OrUnknown::known),
                reports_turn_end,
                reports_user_messages,
            },
        )
    }
}
