//! The Workflow panel at the right edge of a task's window: the same panel as beside the canvas, for this task.
//! Picking another task in it opens that task.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{PlanApproval, SwimlaneRole, Task, WorkflowDetail, WorkflowViewTask};
use kangentic_ui_board::board_page::lane_role;
use kangentic_ui_common::Tooltip;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{WORKFLOW, X};
use kangentic_ui_pop_out::app::use_pop_out_app;
use kangentic_ui_pop_out::read_descriptor::is_pop_out_window;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::workflows::WatchedReadFailure;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, use_effect_on, use_shown};
use kangentic_ui_stores_board::window::ToastVariant;

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::canvas::workflow_graph::{DONE_COLOR_FALLBACK, find_task};
use crate::detail::workflow_dialogs::RemoveTaskDialog;
use crate::detail::workflow_inspector::{
    InspectorActions, InspectorPlace, LinkChange, WorkflowInspector,
};
use crate::workflow_origin::current_workflow_origin;

pub const TASK_WORKFLOW_PANEL_WIDTH: u32 = 400;

/// Opens a linked task: here when its project is open, else once that project is.
fn open_linked(app: &WorkflowsApp, detail: Option<&WorkflowDetail>, own_key: &str, key: &str) {
    if key.is_empty() || key == own_key {
        return;
    }
    let linked = detail.and_then(|detail| find_task(detail, key));
    let Some((linked, card)) = linked.and_then(|linked| Some((linked, linked.task.as_ref()?)))
    else {
        return;
    };
    let board = &app.board;
    if board.project_id().as_ref() == Some(&linked.project_id) {
        board.open_detail(&card.id, false);
        return;
    }
    let pending = Some(card.id.clone());
    board
        .sessions
        .set(|state| state.pending_open_task_id = pending);
    drop(board.projects.open_project(&linked.project_id));
}

/// Opens the workflow on its page, and closes the page that is over it.
fn open_workflow(app: &WorkflowsApp, home_project_id: &str, workflow_id: &str, task_key: &str) {
    let origin = current_workflow_origin(app);
    if app.monitor.get().monitor_open {
        app.monitor.close();
    }
    if app.graph.get().graph_open {
        app.graph.close();
    }
    if app.usage.get().stats_open {
        app.usage.close();
    }
    let page = &app.board.workflows_page;
    page.open_workflow(home_project_id, workflow_id, Some(task_key), origin);
}

/// The workflow of a task, with the task in it.
#[derive(Clone, PartialEq)]
struct Shown {
    home_project_id: String,
    workflow_id: String,
    detail: Shared<WorkflowDetail>,
    task: WorkflowViewTask,
}

#[component]
fn PanelInspector(
    shown: Shown,
    done_column_color: String,
    in_pop_out: bool,
    onremove: Callback<()>,
    drawn_at: f64,
) -> Element {
    let app = use_workflows_app();
    let held = use_reactive(&shown, |shown| shown);
    let shown_now = use_memo(held);
    let workflows = app.board.workflows.clone();
    let pick = {
        let app = app.clone();
        use_callback(move |key: String| {
            let shown = shown_now.peek();
            open_linked(&app, Some(&shown.detail), &shown.task.key, &key);
        })
    };
    let actions = InspectorActions {
        onselecttask: pick,
        onopentask: pick,
        onrequestremove: use_callback(move |_: String| onremove.call(())),
        onsetroute: {
            let workflows = workflows.clone();
            use_callback(move |(key, columns): (String, Vec<String>)| {
                let shown = shown_now.peek();
                drop(workflows.set_route_in(
                    &shown.home_project_id,
                    &shown.workflow_id,
                    &key,
                    &columns,
                ));
            })
        },
        onsetwait: {
            let workflows = workflows.clone();
            use_callback(move |(key, columns): (String, Vec<String>)| {
                let shown = shown_now.peek();
                drop(workflows.set_wait_in(
                    &shown.home_project_id,
                    &shown.workflow_id,
                    &key,
                    &columns,
                ));
            })
        },
        onsetlink: {
            let workflows = workflows.clone();
            use_callback(move |change: LinkChange| {
                let shown = shown_now.peek();
                drop(workflows.set_link_in(
                    &shown.home_project_id,
                    &shown.workflow_id,
                    &change.blocker_key,
                    &change.blocked_key,
                    change.linked,
                ));
            })
        },
        onsettaskplanapproval: {
            let set = use_callback(move |(key, approval): (String, Option<PlanApproval>)| {
                let shown = shown_now.peek();
                let (home, workflow_id) = (&shown.home_project_id, &shown.workflow_id);
                drop(workflows.set_task_plan_approval_in(home, workflow_id, &key, approval));
            });
            Some(set)
        },
        onrefuse: {
            let toasts = app.board.toasts.clone();
            use_callback(move |message: String| {
                let title = t!("Route step refused");
                toasts.add_toast(NewToast::timed(ToastVariant::Warning, title, message));
            })
        },
        onopenworkflow: {
            let open = use_callback(move |()| {
                let shown = shown_now.peek();
                open_workflow(
                    &app,
                    &shown.home_project_id,
                    &shown.workflow_id,
                    &shown.task.key,
                );
            });
            (!in_pop_out).then_some(open)
        },
    };
    rsx! {
        WorkflowInspector {
            detail: shown.detail,
            selected_task_key: shown.task.key,
            plan_held: false,
            done_column_color,
            visible_keys: None,
            variant: InspectorPlace::TaskDetail,
            actions,
            drawn_at,
        }
    }
}

#[component]
pub fn TaskWorkflowPanel(
    task: Shared<Task>,
    task_project_id: Option<String>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_workflows_app();
    let pop_out = use_pop_out_app();
    let in_pop_out = is_pop_out_window(&*pop_out.page);
    let present = |id: Option<String>| id.filter(|id| !id.is_empty());
    let workflow_id = present(task.workflow_id.clone());
    let home_project_id = present(task.workflow_project_id.clone().or(task_project_id));
    let mut removing = use_signal(|| false);

    let watched_id = workflow_id.clone().unwrap_or_default();
    let (detail, read_failure) = use_store(app.board.workflows.store(), move |state| {
        let watched = state.watched_details.get(&watched_id);
        let detail = watched.and_then(|watched| watched.detail.clone());
        (detail, watched.and_then(|watched| watched.read_failure))
    });
    let board_project_id = use_store(app.board.projects.store(), |state| {
        state
            .current_project
            .as_ref()
            .map(|project| project.id.clone())
    });
    let is_open_board = home_project_id == board_project_id;
    let home_board_id = detail
        .as_ref()
        .and_then(|detail| detail.home_board_id.clone());
    let live_home_board_id = home_board_id.filter(|_| is_open_board);
    let open_board_color = use_shown(&BOARD, live_home_board_id, |state, home_board_id| {
        let home_board_id = home_board_id.as_ref()?;
        let done = state.swimlanes.iter().find(|lane| {
            lane.board_id == *home_board_id && lane_role(lane) == Some(SwimlaneRole::Done)
        })?;
        Some(done.color.clone())
    });
    let done_column_color = open_board_color
        .or_else(|| {
            let detail = detail.as_ref()?;
            let ends = detail.board_ends.get(detail.home_board_id.as_ref()?)?;
            ends.done.as_ref()?.color.clone()
        })
        .unwrap_or_else(|| DONE_COLOR_FALLBACK.to_owned());

    let workflows = app.board.workflows.clone();
    use_effect_on(
        (workflow_id.clone(), home_project_id.clone(), in_pop_out),
        {
            let workflows = workflows.clone();
            move |(workflow_id, home_project_id, in_pop_out)| {
                let watch =
                    workflows.watch_detail(home_project_id.as_ref()?, workflow_id.as_ref()?);
                if *in_pop_out {
                    // A detached window loads no projects, and the bar at the top takes its color from this list.
                    drop(workflows.load_all_workflows());
                }
                Some(watch)
            }
        },
    );

    let view_task = detail
        .as_ref()
        .and_then(|detail| find_task(detail, &task.id).cloned());
    let shown = match (&workflow_id, &home_project_id, &detail, view_task) {
        (Some(workflow_id), Some(home_project_id), Some(detail), Some(task)) => Some(Shown {
            home_project_id: home_project_id.clone(),
            workflow_id: workflow_id.clone(),
            detail: detail.clone(),
            task,
        }),
        _ => None,
    };
    let has_workflow = workflow_id.is_some() && home_project_id.is_some();
    let body = if !has_workflow {
        rsx! {
            div { class: "p-4 text-sm text-fg-faint", {t!("This task is not in a workflow.")} }
        }
    } else if read_failure == Some(WatchedReadFailure::Gone) {
        rsx! {
            div { class: "p-4 text-sm text-fg-faint", "data-testid": "workflow-panel-gone",
                {t!("The workflow this task was in no longer exists.")}
            }
        }
    } else if let Some(detail) = &detail {
        if let Some(shown) = shown.clone() {
            rsx! {
                PanelInspector {
                    shown,
                    done_column_color,
                    in_pop_out,
                    onremove: move |()| removing.set(true),
                    drawn_at: app.board.others.local_time().now,
                }
            }
        } else {
            let workflow_title = detail.workflow.title.as_str();
            rsx! {
                div { class: "p-4 text-sm text-fg-faint",
                    {t!("This task is no longer in {workflowTitle}.", workflowTitle = workflow_title)}
                }
            }
        }
    } else if read_failure == Some(WatchedReadFailure::Unreadable) {
        rsx! {
            div {
                class: "p-4 text-sm text-fg-faint",
                "data-testid": "workflow-panel-unreadable",
                {t!("The workflow this task is in could not be loaded.")}
            }
        }
    } else {
        rsx! {
            div { class: "p-4 text-sm text-fg-faint", "data-testid": "workflow-panel-loading", {t!("Loading...")} }
        }
    };
    let leaving = shown.filter(|_| removing()).map(Rc::new);
    rsx! {
        div {
            class: "shrink-0 min-h-0 flex flex-col border-l border-edge bg-surface-raised overflow-hidden",
            width: "{TASK_WORKFLOW_PANEL_WIDTH}px",
            "data-testid": "task-workflow-panel",
            div {
                class: "flex items-center gap-2 h-10 shrink-0 px-4 border-b border-edge text-[13px] font-semibold text-fg-secondary",
                "data-testid": "task-workflow-panel-header",
                Icon { icon: WORKFLOW, size: 15.0, class: "text-fg-muted" }
                {t!("Workflow")}
                Tooltip {
                    label: t!("Close workflow panel"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onclose.call(()),
                            "aria-label": t!("Close workflow panel"),
                            class: "ml-auto p-1 rounded text-fg-faint hover:text-fg-secondary hover:bg-surface-hover transition-colors",
                            "data-testid": "task-workflow-panel-close",
                            ..tip,
                            Icon { icon: X, size: 14.0 }
                        }
                    },
                }
            }
            div { class: "flex-1 min-h-0 flex flex-col", {body} }
            if let Some(leaving) = leaving {
                RemoveTaskDialog {
                    workflow: leaving.detail.workflow.clone(),
                    task: leaving.task.clone(),
                    onconfirm: move |()| {
                        removing.set(false);
                        let (home, workflow_id) = (&leaving.home_project_id, &leaving.workflow_id);
                        drop(workflows.remove_task_in(home, workflow_id, &leaving.task.key));
                    },
                    oncancel: move |()| removing.set(false),
                }
            }
        }
    }
}
