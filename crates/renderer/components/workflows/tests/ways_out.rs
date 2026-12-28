//! The ways out of the Workflows page: to the board of a project, and back from an open workflow. The cases are
//! those of `tests/unit/show-project-board.test.ts`, `workflow-back.test.ts` and `update-state.test.ts`. What comes
//! after a late answer of the main process is in the walks of the example, because the answer waits by the browser's
//! timer.

#[allow(
    dead_code,
    reason = "the app of the example, of which a test takes a part"
)]
#[path = "../../board/examples/pages/app/mod.rs"]
mod app;
#[allow(
    dead_code,
    reason = "the app of the example, of which a test takes a part"
)]
#[path = "../examples/pages/dialogs.rs"]
mod dialogs;
#[path = "../examples/pages/others.rs"]
mod others;
#[path = "../examples/pages/outside.rs"]
mod outside;
#[path = "../../../pop-out/examples/pages/quiet_app.rs"]
mod quiet_app;
#[allow(
    dead_code,
    reason = "the app of the example, of which a test takes a part"
)]
#[path = "../../common/examples/pages/outside.rs"]
mod shared_outside;
#[allow(
    dead_code,
    reason = "the app of the example, of which a test takes a part"
)]
#[path = "../examples/pages/walk_app.rs"]
mod walk_app;
#[path = "../examples/pages/window.rs"]
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{UpdatePhase, WorkflowStartedWaiter, WorkflowSummary};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_window_manager::store::window_store::OpenWindow;
use kangentic_ui_workflows::app::WorkflowsApp;
use kangentic_ui_workflows::show_project_board::show_project_board;
use kangentic_ui_workflows::update_state::update_needs_attention;
use kangentic_ui_workflows::workflow_back::{
    go_to_workflow_back_target, workflows_page_back_blocked,
};
use kangentic_ui_workflows::workflow_breadcrumb::WorkflowBackTarget;
use kangentic_ui_workflows::workflow_dialogs::{
    DeleteWorkflowDialog, StartWorkflowDialog, WaiterLine,
};
use kangentic_ui_workflows::workflow_origin::current_workflow_origin;
use serde_json::{Value, json};

use app::main_process::{Answers, MainProcess};
use app::use_app_with;
use walk_app::use_walk_app;

/// Noon in UTC on the second of January 2026.
const NOW: f64 = 1_767_355_200_000.0;

/// What a test does in the app, and what came of it.
struct Errand {
    does: fn(&WorkflowsApp) -> Value,
    told: RefCell<Option<(Value, Vec<Value>)>>,
}

#[derive(Clone)]
struct Runs(Rc<Errand>);

impl PartialEq for Runs {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Stage(state: Value, runs: Runs) -> Element {
    let main = use_hook(|| {
        let main = Rc::new(MainProcess::default());
        main.answers.replace(Some(Answers::default()));
        main
    });
    let page = use_app_with(&state, Some(LocalTime::at(NOW)), &main);
    let app = use_walk_app(&page, &state, &json!({}), &main);
    use_hook(|| {
        let answer = (runs.0.does)(&app.app);
        let asked = main
            .asked
            .take()
            .into_iter()
            .map(|asked| json!(asked))
            .collect();
        runs.0.told.replace(Some((answer, asked)));
    });
    VNode::empty()
}

/// What an action answers in an app with an open workflow, and what it asks the main process.
fn in_app(more: &Value, does: fn(&WorkflowsApp) -> Value) -> (Value, Vec<Value>) {
    let project = |id: &str| {
        json!({
            "id": id, "name": id, "path": format!("C:\\Users\\dev\\{id}"), "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "remote": null,
            "group_id": null, "position": 0, "last_opened": "2026-01-02T07:00:00.000Z",
            "created_at": "2026-01-01T07:00:00.000Z",
        })
    };
    let mut state = json!({
        "projects": { "projects": [project("home"), project("mobile")], "currentProject": project("home") },
        "flowsPage": {
            "pageOpen": true,
            "view": { "kind": "workflow", "homeProjectId": "home", "workflowId": "wf-1" },
        },
        "board": { "activeView": "backlog" },
    });
    for (name, value) in more.as_object().into_iter().flatten() {
        state[name.as_str()] = value.clone();
    }
    let errand = Rc::new(Errand {
        does,
        told: RefCell::default(),
    });
    let runs = Runs(errand.clone());
    VirtualDom::new_with_props(Stage, StageProps { state, runs }).rebuild_in_place();
    errand.told.take().expect("the app was drawn")
}

/// Where the app is after a way out.
fn place(app: &WorkflowsApp) -> Value {
    let page = &app.board;
    let sessions = page.sessions.get();
    json!({
        "page": page.workflows_page.get().page_open,
        "monitor": app.monitor.get().monitor_open,
        "view": page.board.get().active_view,
        "task": sessions.detail_task_id,
        "pending": sessions.pending_open_task_id,
    })
}

#[test]
fn the_board_of_the_open_project_shows_with_no_project_opened() {
    let (at, asked) = in_app(&json!({}), |app| {
        show_project_board(app, "home", None);
        place(app)
    });
    assert_eq!(
        at,
        json!({ "page": false, "monitor": false, "view": "board", "task": null, "pending": null })
    );
    assert_eq!(asked, Vec::<Value>::new());
}

#[test]
fn a_task_of_the_open_project_opens_on_its_board() {
    let (at, asked) = in_app(&json!({}), |app| {
        show_project_board(app, "home", Some("task-1"));
        place(app)
    });
    assert_eq!(
        at,
        json!({ "page": false, "monitor": false, "view": "board", "task": "task-1", "pending": null })
    );
    assert!(
        !asked.iter().any(|asked| asked[0] == "projects.open"),
        "{asked:?}"
    );
}

#[test]
fn a_task_of_another_project_waits_until_that_project_opens() {
    let (at, asked) = in_app(&json!({}), |app| {
        show_project_board(app, "mobile", Some("task-2"));
        place(app)
    });
    assert_eq!(
        at,
        json!({ "page": false, "monitor": false, "view": "board", "task": null, "pending": "task-2" })
    );
    assert_eq!(asked, [json!(["projects.open", ["mobile"]])]);
}

#[test]
fn another_project_with_no_task_leaves_none_waiting() {
    let (at, asked) = in_app(&json!({}), |app| {
        show_project_board(app, "mobile", None);
        place(app)
    });
    assert_eq!(at["pending"], Value::Null);
    assert_eq!(asked, [json!(["projects.open", ["mobile"]])]);
}

#[test]
fn a_monitor_in_its_own_window_is_raised_and_the_page_stays() {
    let popped_out = json!({ "popOut": { "openInstanceKeys": { "monitor": true } } });
    let (at, asked) = in_app(&popped_out, |app| {
        go_to_workflow_back_target(app, &WorkflowBackTarget::Monitor);
        place(app)
    });
    assert_eq!((&at["page"], &at["monitor"]), (&json!(true), &json!(false)));
    assert_eq!(asked, [json!(["popOut.focus", ["monitor", {}]])]);
}

#[test]
fn a_monitor_with_no_window_opens_in_place_of_the_page() {
    let (at, asked) = in_app(&json!({}), |app| {
        go_to_workflow_back_target(app, &WorkflowBackTarget::Monitor);
        place(app)
    });
    assert_eq!((&at["page"], &at["monitor"]), (&json!(false), &json!(true)));
    assert!(
        !asked.iter().any(|asked| asked[0] == "popOut.focus"),
        "{asked:?}"
    );
}

/// Against what the original answers. `fixtures/record/parts.ts` has the inputs.
#[test]
fn a_workflow_knows_what_it_was_opened_from() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "workflow-origin") {
        let [page_open, monitor_open, monitor_out] =
            [0, 1, 2].map(|place| case.argument::<bool>(place));
        let mut state = json!({
            "flowsPage": { "pageOpen": page_open },
            "monitor": { "monitorOpen": monitor_open },
        });
        if monitor_out {
            state["popOut"] = json!({ "openInstanceKeys": { "monitor": true } });
        }
        if case.argument::<Option<String>>(3).is_none() {
            state["projects"] = json!({ "projects": [], "currentProject": null });
        }
        let (origin, _) = in_app(&state, |app| json!(current_workflow_origin(app)));
        case.assert_returns(&origin);
    }
}

#[test]
fn what_is_over_the_page_holds_the_way_back() {
    let (free, _) = in_app(&json!({}), |app| json!(workflows_page_back_blocked(app)));
    assert_eq!(free, json!(false));
    let (under_settings, _) = in_app(&json!({ "settingsOpen": true }), |app| {
        json!(workflows_page_back_blocked(app))
    });
    assert_eq!(under_settings, json!(true));
    let (under_a_task, _) = in_app(&json!({}), |app| {
        app.windows.open_window(OpenWindow {
            anchor: "task-1".to_owned(),
            title: "Task 1".to_owned(),
            ..OpenWindow::default()
        });
        json!(workflows_page_back_blocked(app))
    });
    assert_eq!(under_a_task, json!(true));
    let (under_a_dialog, _) = in_app(&json!({}), |app| {
        let dialog = app.overlays.create_overlay_entry();
        dialog.open();
        let while_open = workflows_page_back_blocked(app);
        dialog.close();
        json!([while_open, workflows_page_back_blocked(app)])
    });
    assert_eq!(under_a_dialog, json!([true, false]));
}

/// The question before a start that resets two tasks, one of them on another board, and the one before a workflow
/// with two tasks that never started is deleted.
#[component]
fn Questions() -> Element {
    let main = use_hook(|| Rc::new(MainProcess::default()));
    let state = json!({
        "projects": { "projects": [], "currentProject": null },
        "flowsPage": { "pageOpen": true },
        "board": { "activeView": "backlog" },
    });
    let page = use_app_with(&state, Some(LocalTime::at(NOW)), &main);
    use_walk_app(&page, &state, &json!({}), &main);
    let summary = |state: &str| -> WorkflowSummary {
        let summary = json!({
            "workflow": {
                "id": "w1", "title": "Two boards", "brief": null, "source_task_id": null, "state": state,
                "draft": null, "color_slot": 1, "revision": 1, "created_at": "2026-01-01T00:00:00.000Z",
                "started_at": null, "finished_at": null, "paused_at": null, "reopened_tasks": null,
                "agent_name": null, "agent_session_id": null, "agent_cwd": null, "agent_cli_target": null,
                "agent_read_project_ids": [], "plan_approval": null,
            },
            "taskCount": 5, "doneCount": 1, "inProgressCount": 0, "queuedCount": 0, "blockedCount": 0,
            "neverStartedCount": 2, "boardTasks": {}, "agent": null, "stalledTasks": [], "hiddenBoards": [],
            "pausedTasks": [],
        });
        serde_json::from_value(summary).expect("a summary")
    };
    let line = |task: Value, board: Option<&str>| {
        let waiter: WorkflowStartedWaiter = serde_json::from_value(task).expect("a waiter");
        WaiterLine::new(&waiter, board.map(str::to_owned))
    };
    rsx! {
        StartWorkflowDialog {
            summary: summary("draft"),
            started_waiters: vec![
                line(json!({ "projectId": "home", "taskId": "task-1", "displayId": 212 }), None),
                line(json!({ "projectId": "mobile", "taskId": "task-2", "displayId": 7 }), Some("mobile")),
            ],
            source_task_label: None,
            onconfirm: |()| {},
            oncancel: |()| {},
        }
        DeleteWorkflowDialog { summary: summary("running"), onconfirm: |_| {}, oncancel: |()| {} }
    }
}

/// The words are those of `WorkflowDialogs.tsx`.
#[test]
fn a_question_names_what_a_start_resets_and_a_delete_takes_no_more_unless_it_is_ticked() {
    let mut page = VirtualDom::new(Questions);
    page.rebuild_in_place();
    let drawn = dioxus_ssr::render(&page);
    for shown in [
        "Resets 2 running tasks. Any progress will be lost.",
        "Task #212",
        "Task #7",
        " (mobile)",
        "Also delete its 2 tasks that never started",
        // With the box ticked it would say that two others stay.
        "Its 4 unfinished tasks stay where they are, as ordinary tasks.",
    ] {
        assert!(drawn.contains(shown), "{shown} is not in {drawn}");
    }
}

#[test]
fn only_an_update_that_waits_for_someone_needs_attention() {
    use UpdatePhase::{Blocked, Checking, Downloading, Idle, Ready, UpToDate, Waiting};
    for phase in [Idle, Checking, Downloading, UpToDate] {
        assert!(!update_needs_attention(phase), "{phase:?}");
    }
    for phase in [Ready, Waiting, Blocked] {
        assert!(update_needs_attention(phase), "{phase:?}");
    }
}
