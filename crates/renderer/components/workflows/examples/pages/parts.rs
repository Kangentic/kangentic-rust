//! The small parts of the page, its dialogs, its header, its list and the panel beside the canvas, each given what
//! the walk says. The same as `DRAWS` in `../original/main.tsx`.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    PlanApproval, Task, WorkflowStartedWaiter, WorkflowSummary, WorkflowViewTask,
};
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_workflows::canvas::workflow_card_menu::{TaskToDelete, WorkflowCardMenu};
use kangentic_ui_workflows::detail::use_workflows_detail_ownership::use_workflows_detail_ownership;
use kangentic_ui_workflows::detail::workflow_agent_pane::WorkflowAgentPane;
use kangentic_ui_workflows::detail::workflow_breadcrumb::FirstCrumb;
use kangentic_ui_workflows::detail::workflow_dialogs::{
    DeleteWorkflowDialog, RemoveTaskDialog, RenameWorkflowDialog, StartWorkflowDialog, WaiterLine,
};
use kangentic_ui_workflows::detail::workflow_header::WorkflowHeader;
use kangentic_ui_workflows::detail::workflow_inspector::{
    InspectorActions, InspectorPlace, LinkChange, WorkflowInspector,
};
use kangentic_ui_workflows::list::new_workflow_menu::{NewWorkflowMenu, NewWorkflowPlace};
use kangentic_ui_workflows::list::workflows_list_body::WorkflowsListBody;
use kangentic_ui_workflows::list::workflows_page::WorkflowsPage;
use kangentic_ui_workflows::list::workflows_view::WorkflowsView;
use kangentic_ui_workflows::progress::task_workflow_panel::TaskWorkflowPanel;
use kangentic_ui_workflows::progress::workflow_progress::ProgressCounts;
use kangentic_ui_workflows::progress::workflow_progress_pill::WorkflowProgressPill;
use kangentic_ui_workflows::progress::workflow_state_chip::WorkflowStateChip;
use kangentic_ui_workflows::search_palette::SearchPalette;
use kangentic_ui_workflows::updates::updates_page::UpdatesPage;
use serde_json::{Value, json};

use super::app::read;
use super::stage::{DETAIL, PROPS, change_props};

type Told = Callback<Value>;

fn text(props: &Value, name: &str) -> Option<String> {
    props[name].as_str().map(str::to_owned)
}

#[component]
pub fn Part(draw: String, told: Told) -> Element {
    let props = PROPS();
    match draw.as_str() {
        "WorkflowStateChip" => rsx! {
            WorkflowStateChip { state: read::<kangentic_shared_types::WorkflowState>(&props["state"]) }
        },
        "WorkflowProgressPill" => rsx! {
            Pill { given: props }
        },
        "NewWorkflowMenu" => rsx! {
            NewWorkflowMenu {
                variant: if props["variant"] == json!("empty") { NewWorkflowPlace::Empty } else { NewWorkflowPlace::Toolbar },
            }
        },
        "StartWorkflowDialog" => rsx! {
            StartDialog { given: props, told }
        },
        "DeleteWorkflowDialog" => rsx! {
            DeleteWorkflowDialog {
                summary: read::<WorkflowSummary>(&props["summary"]),
                onconfirm: move |never_started: bool| told.call(json!(["confirm", never_started])),
                oncancel: move |()| told.call(json!(["cancel"])),
            }
        },
        "RemoveTaskDialog" => rsx! {
            RemoveTaskDialog {
                workflow: read::<kangentic_shared_types::Workflow>(&props["workflow"]),
                task: read::<WorkflowViewTask>(&props["task"]),
                onconfirm: move |()| told.call(json!(["confirm"])),
                oncancel: move |()| told.call(json!(["cancel"])),
            }
        },
        "RenameWorkflowDialog" => rsx! {
            RenameWorkflowDialog {
                name: text(&props, "name").unwrap_or_default(),
                onrename: move |name: String| told.call(json!(["rename", name])),
                oncancel: move |()| told.call(json!(["cancel"])),
            }
        },
        "WorkflowHeader" => rsx! {
            Header { given: props, told }
        },
        "WorkflowsListBody" => rsx! {
            div { height: "{props[\"height\"].as_f64().unwrap_or(560.0)}px", WorkflowsListBody {} }
        },
        "WorkflowInspector" => rsx! {
            Inspector { told }
        },
        "WorkflowCardMenu" => rsx! {
            CardMenu { given: props, told }
        },
        "WorkflowAgentPane" => rsx! {
            div { class: "flex", height: "{props[\"height\"].as_f64().unwrap_or(420.0)}px",
                WorkflowAgentPane {
                    workflow_id: text(&props, "workflowId").unwrap_or_default(),
                    floating: props["floating"] == json!(true),
                }
            }
        },
        "WorkflowsPage" => rsx! {
            Page {}
        },
        "WorkflowsView" => rsx! {
            div { height: "{props[\"height\"].as_f64().unwrap_or(700.0)}px", WorkflowsView {} }
        },
        "TaskWorkflowPanel" => rsx! {
            div { class: "flex", height: "{props[\"height\"].as_f64().unwrap_or(620.0)}px",
                TaskWorkflowPanel {
                    task: read::<Shared<Task>>(&props["task"]),
                    task_project_id: text(&props, "taskProjectId"),
                    onclose: move |()| told.call(json!(["close"])),
                }
            }
        },
        "UpdatesPage" => rsx! {
            UpdatesPage {}
        },
        "SearchPalette" => rsx! {
            Palette { told }
        },
        other => rsx! { "There is no {other}" },
    }
}

/// The frame around the palette: it goes when the palette closes.
#[component]
fn Palette(told: Told) -> Element {
    let mut is_open = use_signal(|| true);
    if !is_open() {
        return VNode::empty();
    }
    rsx! {
        SearchPalette {
            onclose: move |()| {
                told.call(json!(["close"]));
                is_open.set(false);
            },
        }
    }
}

/// The page as the frame of the app shows it.
#[component]
fn Page() -> Element {
    use_workflows_detail_ownership();
    rsx! { WorkflowsPage {} }
}

#[component]
fn Pill(given: Value) -> Element {
    let props = given;
    let counts = &props["counts"];
    let number = |name: &str| counts[name].as_i64().unwrap_or_default();
    rsx! {
        div { class: "@container",
            WorkflowProgressPill {
                counts: ProgressCounts {
                    total: number("total"),
                    done: number("done"),
                    working: number("working"),
                    needs_you: number("needsYou"),
                },
                stretch: props["stretch"] == json!(true),
            }
        }
    }
}

#[component]
fn StartDialog(given: Value, told: Told) -> Element {
    let props = given;
    let waiters: Vec<WorkflowStartedWaiter> = read(&props["startedWaiters"]);
    let names = &props["boardNames"];
    let lines = waiters
        .iter()
        .map(|waiter| WaiterLine::new(waiter, text(names, &waiter.project_id)));
    rsx! {
        StartWorkflowDialog {
            summary: read::<WorkflowSummary>(&props["summary"]),
            started_waiters: lines.collect::<Vec<_>>(),
            source_task_label: text(&props, "sourceTaskLabel"),
            onconfirm: move |()| told.call(json!(["confirm"])),
            oncancel: move |()| told.call(json!(["cancel"])),
        }
    }
}

fn first_crumb(props: &Value) -> Option<FirstCrumb> {
    let crumb = props.get("firstCrumb").filter(|crumb| !crumb.is_null())?;
    Some(if crumb["kind"] == json!("monitor") {
        FirstCrumb::Monitor
    } else {
        FirstCrumb::Project {
            project_id: read(&crumb["projectId"]),
            name: read(&crumb["name"]),
        }
    })
}

#[component]
fn Header(given: Value, told: Told) -> Element {
    let props = given;
    let says = move |what: &'static str| move |()| told.call(json!([what]));
    rsx! {
        WorkflowHeader {
            summary: read::<Option<WorkflowSummary>>(&props["summary"]),
            task_count: DETAIL().map(|detail| detail.tasks.len()),
            plan_held: props["planHeld"] == json!(true),
            home_project_id: text(&props, "homeProjectId"),
            workflow_id: text(&props, "workflowId"),
            find_query: text(&props, "findQuery").unwrap_or_default(),
            onfindchange: move |query: String| {
                told.call(json!(["find", query]));
                change_props(&json!({ "findQuery": query }));
            },
            first_crumb: first_crumb(&props),
            onfirstcrumb: says("first-crumb"),
            onworkflows: says("workflows"),
            onrename: says("rename"),
            onstart: says("start"),
            onpause: says("pause"),
            onresume: says("resume"),
            ondelete: says("delete"),
        }
    }
}

/// The page around the panel: it keeps the picked task, as `WorkflowsView` does.
#[component]
fn Inspector(told: Told) -> Element {
    let page = use_board_page();
    let props = PROPS();
    let Some(detail) = DETAIL() else {
        return VNode::empty();
    };
    let keys: Option<HashSet<String>> = read(&props["visibleKeys"]);
    let in_task = props["variant"] == json!("taskDetail");
    let actions = InspectorActions {
        onselecttask: use_callback(move |key: String| {
            told.call(json!(["select", key]));
            change_props(&json!({ "selectedTaskKey": key }));
        }),
        onopentask: use_callback(move |key: String| told.call(json!(["open", key]))),
        onrequestremove: use_callback(move |key: String| told.call(json!(["remove", key]))),
        onsetroute: use_callback(move |(key, columns): (String, Vec<String>)| {
            told.call(json!(["route", key, columns]));
        }),
        onsetwait: use_callback(move |(key, columns): (String, Vec<String>)| {
            told.call(json!(["wait", key, columns]));
        }),
        onsetlink: use_callback(move |change: LinkChange| {
            told.call(json!([
                "link",
                change.blocker_key,
                change.blocked_key,
                change.linked
            ]));
        }),
        onrefuse: use_callback(move |why: String| told.call(json!(["refuse", why]))),
        onopenworkflow: {
            let open = use_callback(move |()| told.call(json!(["open-workflow"])));
            in_task.then_some(open)
        },
        onsettaskplanapproval: {
            let set = use_callback(move |(key, approval): (String, Option<PlanApproval>)| {
                told.call(json!(["plan-approval", key, approval]));
            });
            (props["fixedPlanApproval"] != json!(true)).then_some(set)
        },
    };
    rsx! {
        div { class: "flex", height: "{props[\"height\"].as_f64().unwrap_or(620.0)}px",
            WorkflowInspector {
                detail,
                selected_task_key: text(&props, "selectedTaskKey"),
                plan_held: props["planHeld"] == json!(true),
                done_column_color: "#10b981",
                visible_keys: keys.map(Rc::new),
                variant: if in_task { InspectorPlace::TaskDetail } else { InspectorPlace::Canvas },
                actions,
                drawn_at: page.others.local_time().now,
            }
        }
    }
}

/// The page around the menu: it goes when the menu closes.
#[component]
fn CardMenu(given: Value, told: Told) -> Element {
    let props = given;
    let page = use_board_page();
    let mut is_open = use_signal(|| true);
    let view_task = use_hook(|| Rc::new(read::<WorkflowViewTask>(&props["viewTask"])));
    let task = use_hook(|| {
        let task: Option<Shared<Task>> = read(&props["viewTask"]["task"]);
        task.or_else(|| page.board.get().tasks.first().cloned())
    });
    let onclose = use_callback(move |()| {
        told.call(json!(["close"]));
        is_open.set(false);
    });
    let Some(task) = task.filter(|_| is_open()) else {
        return VNode::empty();
    };
    let on_board = EventHandler::new(move |view_task: Rc<WorkflowViewTask>| {
        told.call(json!(["on-board", view_task.key]));
    });
    rsx! {
        WorkflowCardMenu {
            view_task,
            task,
            position: read(&props["position"]),
            onclose,
            onopenonboard: (props["detached"] != json!(true)).then_some(on_board),
            ondelete: move |gone: TaskToDelete| told.call(json!(["delete", gone.task.id, gone.project_id])),
        }
    }
}
