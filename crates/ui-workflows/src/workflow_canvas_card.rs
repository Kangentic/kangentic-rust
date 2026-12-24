//! A task on the canvas, drawn as its card on the board is.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    AppConfigCardDensity, Number, Task, TaskRunMode, WorkflowBoardEnds, WorkflowTaskPlace, WorkflowViewTask,
};
use kangentic_ui_board::task_card_view::{
    TaskCardBody, TaskCardCompactBody, WorkflowWaitingBar, task_card_frame_class, use_task_card_view_model,
};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, use_shown};

use crate::workflow_strip::{ProjectStripLabel, WorkflowCardStrip};

/// A task that is only planned, as the card needs it: a task with nothing done yet.
#[must_use]
pub fn planned_as_task(view_task: &WorkflowViewTask) -> Task {
    let planned = view_task.planned.as_ref();
    let now = "1970-01-01T00:00:00.000Z";
    Task {
        id: view_task.key.clone(),
        display_id: Number::new(0.0),
        title: view_task.title.clone(),
        description: planned
            .map(|planned| planned.description.clone())
            .unwrap_or_default(),
        issue_links: Vec::new(),
        artifacts: Vec::new(),
        swimlane_id: String::new(),
        position: Number::new(0.0),
        agent: None,
        session_id: None,
        worktree_path: None,
        worktree_folder: None,
        worktree_skip_reason: None,
        branch_name: None,
        pr_number: None,
        pr_url: None,
        pr_state: None,
        pr_merge_readiness: None,
        pr_head_sha: None,
        pr_head_branch: None,
        pr_head_repository: None,
        pr_maintainer_can_push: None,
        pr_head_local_sha: None,
        head_sha: None,
        pushed_branch: None,
        external_id: None,
        external_source: None,
        external_url: None,
        base_branch: None,
        resolved_base_branch: None,
        use_worktree: None,
        labels: planned.map(|planned| planned.labels.clone()).unwrap_or_default(),
        priority: planned.map_or(Number::new(0.0), |planned| planned.priority),
        model_override: None,
        effort_override: None,
        agent_override: None,
        permission_mode: None,
        auto_command: None,
        profile_id: None,
        run_mode: TaskRunMode::ColumnSettings.into(),
        automations_disabled: false,
        workflow_id: None,
        workflow_project_id: None,
        route_start_swimlane_id: planned.and_then(|planned| planned.route_start_swimlane_id.clone()),
        route_last_swimlane_id: planned.and_then(|planned| planned.route_last_swimlane_id.clone()),
        skipped_swimlane_ids: planned
            .map(|planned| planned.skipped_swimlane_ids.clone())
            .unwrap_or_default(),
        wait_swimlane_ids: planned
            .map(|planned| planned.wait_swimlane_ids.clone())
            .unwrap_or_default(),
        canvas_x: view_task.canvas_x,
        canvas_y: view_task.canvas_y,
        plan_approval: planned.and_then(|planned| planned.plan_approval.clone()),
        attachment_count: Number::new(0.0),
        auto_command_state: None,
        auto_command_text: None,
        auto_command_error: None,
        auto_command_at: None,
        detail_view_state: None,
        archived_at: None,
        created_at: now.to_owned(),
        updated_at: now.to_owned(),
        local_artifacts: None,
        external_repository: None,
    }
}

/// What a card in To Do says about its wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowWaiting {
    pub label: String,
    pub paused: bool,
}

#[component]
pub fn WorkflowCanvasCard(
    view_task: Shared<WorkflowViewTask>,
    selected: bool,
    waiting: Option<WorkflowWaiting>,
    project_name: String,
    done_color: Option<String>,
    ends: Option<Rc<WorkflowBoardEnds>>,
) -> Element {
    let task_id = view_task.task.as_ref().map(|task| task.id.clone());
    let live_task = use_shown(&BOARD, task_id, |board, task_id| {
        let id = task_id.as_ref()?;
        board.tasks.iter().rfind(|task| task.id == *id).cloned()
    });
    let (snapshot_task, steps) = use_memo_with(view_task.clone(), |view_task| {
        let task = view_task.task.clone();
        let task = task.unwrap_or_else(|| planned_as_task(view_task));
        (Shared::new(task), Rc::new(view_task.steps.clone()))
    });
    let task = live_task.unwrap_or(snapshot_task);
    let view = use_task_card_view_model(&task);
    let strip = rsx! {
        WorkflowCardStrip {
            leading: rsx! {
                ProjectStripLabel { name: project_name, test_id: "workflow-card-project" }
            },
            steps,
            ends,
            place: view_task.place,
        }
    };
    let is_selected = if selected { "true" } else { "false" };
    if view_task.place == WorkflowTaskPlace::Done {
        let frame = if selected {
            "border !border-accent"
        } else {
            "border border-[color:var(--workflow-done-color)]"
        };
        return rsx! {
            div {
                class: "flex flex-col overflow-hidden bg-surface-raised/60 rounded-md select-none transition-colors {frame}",
                style: done_color.map(|color| format!("--workflow-done-color: {color};")),
                "data-workflow-task-key": view_task.key.clone(),
                "data-selected": is_selected,
                "data-testid": "workflow-canvas-card",
                {strip}
                div { class: "px-2.5 py-1.5",
                    TaskCardCompactBody { task, view }
                }
            }
        };
    }
    let idle_footer = waiting.map(|waiting| {
        rsx! {
            WorkflowWaitingBar { label: waiting.label, paused: waiting.paused }
        }
    });
    let density = view.card_density.clone();
    let header_inset = if density.known() == Some(AppConfigCardDensity::Comfortable) {
        "-mx-3 -mt-3 mb-2"
    } else {
        "-mx-2.5 -mt-2.5 mb-2"
    };
    // The canvas has a selection of its own, so the board's highlight does not show here.
    let frame = task_card_frame_class(false, view.title_mark.is_idle, &density);
    let border = if selected { "!border-accent" } else { "" };
    rsx! {
        div {
            class: "flex flex-col overflow-hidden {frame} select-none transition-colors {border}",
            "data-workflow-task-key": view_task.key.clone(),
            "data-selected": is_selected,
            "data-testid": "workflow-canvas-card",
            div { class: header_inset, {strip} }
            TaskCardBody {
                task,
                view,
                density,
                hide_display_id: view_task.place == WorkflowTaskPlace::Planned,
                idle_footer,
                stalled: view_task.stall_reason.is_some(),
            }
        }
    }
}
