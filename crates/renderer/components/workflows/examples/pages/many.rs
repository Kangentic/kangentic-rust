//! A workflow of 100 tasks in ten columns, which keeps what is done to it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{WorkflowCanvasPosition, WorkflowDetail, WorkflowViewLink};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_workflows::canvas::workflow_canvas::{MoveCards, WorkflowCanvas};
use kangentic_ui_workflows::canvas::workflow_layout::Point;
use serde_json::{Value, json};

use super::app::{read, use_app};

const TASKS: usize = 100;
const A_COLUMN: usize = 10;

fn planned(index: usize) -> Value {
    let key = format!("task-{index}");
    let title = format!("Task number {index}");
    json!({
        "key": key, "projectId": "project-1", "task": null, "title": title, "displayId": null, "place": "planned",
        "swimlaneId": null, "steps": [], "canvasX": null, "canvasY": null, "unnamedBlockerCount": 0,
        "stallReason": null, "planApproval": null,
        "planned": {
            "key": key, "title": title, "description": "What there is to do, in a sentence or two of its own.",
            "project_id": null, "existing_task_id": null, "route_start_swimlane_id": null,
            "route_last_swimlane_id": null, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
            "labels": ["one", "two"], "priority": index % 4, "canvas_x": null, "canvas_y": null,
            "plan_approval": null, "base_branch": null, "use_worktree": null, "run_mode": "column_settings",
            "profile_id": null, "agent_override": null, "model_override": null, "effort_override": null,
            "permission_mode": null,
        },
    })
}

fn workflow() -> WorkflowDetail {
    let tasks: Vec<Value> = (0..TASKS).map(planned).collect();
    let links: Vec<Value> = (A_COLUMN..TASKS)
        .map(|index| {
            json!({
                "blockerKey": format!("task-{}", index - A_COLUMN),
                "blockedKey": format!("task-{index}"),
            })
        })
        .collect();
    read(&json!({
        "workflow": {
            "id": "workflow-1", "title": "A hundred tasks", "brief": null, "source_task_id": null, "state": "draft",
            "draft": null, "color_slot": 1, "revision": 1, "created_at": "2026-01-02T00:00:00.000Z",
            "started_at": null, "finished_at": null, "paused_at": null, "reopened_tasks": null, "agent_name": null,
            "agent_session_id": null, "agent_cwd": null, "agent_cli_target": null, "agent_read_project_ids": [],
            "plan_approval": null,
        },
        "homeProjectId": "project-1", "tasks": tasks, "links": links, "projectNames": { "project-1": "sample" },
        "boardEnds": {}, "startedWaiters": [],
    }))
}

fn put(detail: &mut WorkflowDetail, positions: &[WorkflowCanvasPosition]) {
    for position in positions {
        for task in detail
            .tasks
            .iter_mut()
            .filter(|task| task.key == position.key)
        {
            task.canvas_x = Some(position.x);
            task.canvas_y = Some(position.y);
        }
    }
}

#[component]
pub fn ManyTasks() -> Element {
    use_app(&json!({}), None);
    let mut detail = use_signal(|| Shared::new(workflow()));
    let mut selected = use_signal(|| None::<String>);
    let mut change = move |change: &dyn Fn(&mut WorkflowDetail)| {
        let mut next = (**detail.peek()).clone();
        change(&mut next);
        detail.set(Shared::new(next));
    };
    let on_move_cards = use_hook(|| {
        MoveCards::new(move |positions, _| {
            let mut change = change;
            change(&|detail| put(detail, &positions));
        })
    });
    rsx! {
        div { class: "fixed inset-0", "data-walk": "true",
            WorkflowCanvas {
                detail: detail(),
                selected_task_key: selected(),
                editable: true,
                plan_held: false,
                on_select_task: move |key| selected.set(key),
                on_open_task: |_| {},
                on_move_cards,
                on_link: move |(blocker_key, blocked_key): (String, String)| {
                    change(&|detail| detail.links.push(WorkflowViewLink {
                        blocker_key: blocker_key.clone(),
                        blocked_key: blocked_key.clone(),
                    }));
                },
                visible_keys: None::<Rc<_>>,
                add_task_refusal: None,
                on_add_task: |()| {},
                on_auto_layout: move |()| {
                    change(&|detail| for task in &mut detail.tasks {
                        task.canvas_x = None;
                        task.canvas_y = None;
                    });
                },
                on_card_context_menu: |_: (String, Point)| {},
                done_column_color: "#10b981",
            }
        }
    }
}
