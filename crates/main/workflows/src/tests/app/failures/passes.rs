//! What a pass of the engine does about a project it cannot read, has not opened, or does not show.

use serde_json::{Value, json};

use super::{
    TASK, TODO_A, TODO_B, WORKFLOW, events, finds, logged, member, pass, reports, start_in,
    text_of, workflow,
};
use crate::tests::app::{TestApp, with_world};

/// Lets the engine make one more pass.
fn another_pass(app: &TestApp) {
    app.workflows.wake_engine(None);
    pass(app);
}

fn peeks(events: &[Value]) -> usize {
    events
        .iter()
        .filter(|event| **event == json!(["peek", "b"]))
        .count()
}

fn link(blocker_project: &str, blocker: &str) -> String {
    format!(
        "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at) \
         VALUES ('l', '{WORKFLOW}', '{blocker_project}', '{blocker}', 'a', '{TASK}', 't')"
    )
}

#[test]
fn a_project_that_is_opened_while_the_engine_waits_is_not_read_a_second_way() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "at": "unopened" }],
        "during": { "look": [["open", "b"]] },
        "turns": { "idlePasses": true },
    });
    with_world(world, |app| {
        app.workflows.register_engine(app.window());
        pass(app);
        let asked = events(app);
        assert!(asked.contains(&json!(["open", "b"])), "{asked:?}");
        assert_eq!(peeks(&asked), 0, "{asked:?}");
    });
}

#[test]
fn a_project_that_left_the_list_is_read_anew_when_it_comes_back() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "at": "unopened", "hidden": true }],
        "turns": { "idlePasses": true, "shown": ["b"] },
    });
    with_world(world, |app| {
        app.workflows.register_engine(app.window());
        pass(app);
        assert_eq!(peeks(&events(app)), 1);
        another_pass(app);
        assert_eq!(peeks(&events(app)), 0);
        app.fake.set(&json!({ "shown": [] }));
        another_pass(app);
        app.fake.set(&json!({ "shown": ["b"] }));
        another_pass(app);
        assert_eq!(peeks(&events(app)), 1);
    });
}

#[test]
fn a_project_that_cannot_be_read_is_named_in_the_log_once() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "at": "unopened" }],
        "turns": { "idlePasses": true, "unreadable": { "b": "locked" } },
    });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            pass(app);
            another_pass(app);
            let line = "Could not read project b; no workflow completes until it can be read, and the engine keeps trying: database is locked";
            assert_eq!(lines.count(line), 1);
        });
        assert_eq!(reports(&events(app), "unread"), 1);
    });
}

#[test]
fn a_hidden_board_that_cannot_be_read_is_reported() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "at": "unopened", "hidden": true }],
        "rows": { "a": [workflow("running")] },
        "turns": { "idlePasses": true, "unreadable": { "b": "locked" } },
    });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            pass(app);
            assert_eq!(
                lines.count("Could not read hidden project b: database is locked"),
                1
            );
        });
        assert_eq!(reports(&events(app), "hidden_project_read"), 1);
    });
}

#[test]
fn a_workflow_with_a_task_on_a_hidden_board_does_not_complete() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "hidden": true }],
        "rows": { "a": [workflow("running")], "b": [member(TODO_B)] },
        "turns": { "idlePasses": true },
    });
    with_world(world, |app| {
        app.workflows.register_engine(app.window());
        let complete = json!({ "kind": "complete", "workflowId": WORKFLOW, "homeProjectId": "a" });
        finds(app, &[complete]);
        pass(app);
        assert!(
            events(app)
                .iter()
                .all(|event| event[1] != "workflow:completed")
        );
        assert_eq!(
            text_of(app, "SELECT state FROM workflows").as_deref(),
            Some("running")
        );
    });
}

#[test]
fn while_a_project_is_unread_nothing_completes_and_what_waits_on_it_does_not_start() {
    let free = format!(
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id, workflow_project_id) \
         VALUES ('free-task', 'Free', 8, '{TODO_A}', 1, 't', 't', '{WORKFLOW}', 'a')"
    );
    let dead = format!(
        "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at) \
         VALUES ('dead', '{WORKFLOW}', 'a', 'gone', 'a', 'free-task', 't')"
    );
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "at": "unopened" }],
        "rows": { "a": [workflow("running"), member(TODO_A), free, link("b", "blocker"), dead] },
        "turns": { "idlePasses": true, "unreadable": { "b": "locked" } },
    });
    with_world(world, |app| {
        app.workflows.register_engine(app.window());
        let mut unblocked = start_in("a", TODO_A);
        unblocked["taskId"] = json!("free-task");
        let complete = json!({ "kind": "complete", "workflowId": WORKFLOW, "homeProjectId": "a" });
        let resume = json!({
            "kind": "resume-reopened", "workflowId": WORKFLOW, "homeProjectId": "a",
            "taskIds": [], "waitedOn": [],
        });
        let drop_dead = json!({
            "kind": "drop-links", "workflowId": WORKFLOW, "homeProjectId": "a",
            "links": [{
                "blockerProjectId": "a", "blockerTaskId": "gone",
                "blockedProjectId": "a", "blockedTaskId": "free-task",
            }],
        });
        finds(
            app,
            &[
                drop_dead,
                complete,
                resume,
                start_in("a", TODO_A),
                unblocked,
            ],
        );
        pass(app);
        // A link to a task that is gone is dropped all the same.
        assert_eq!(
            text_of(app, "SELECT group_concat(id) FROM task_links").as_deref(),
            Some("l")
        );
        let asked = events(app);
        let moved: Vec<&Value> = asked.iter().filter(|event| event[0] == "move").collect();
        assert_eq!(moved.len(), 1, "{asked:?}");
        assert_eq!(moved[0][1]["taskId"], "free-task");
        assert_eq!(
            text_of(app, "SELECT state FROM workflows").as_deref(),
            Some("running")
        );
    });
}

#[test]
fn a_link_whose_end_cannot_be_looked_up_stops_the_pass_and_stays() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "rows": { "a": [workflow("running"), member(TODO_A), link("b", "blocker")] },
        "turns": { "idlePasses": true, "closed": ["b"] },
    });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            pass(app);
            assert_eq!(
                lines.count("Evaluation failed: The database connection is not open"),
                1
            );
        });
        let asked = events(app);
        assert_eq!(reports(&asked, "evaluate"), 1, "{asked:?}");
        assert!(asked.iter().all(|event| event[0] != "plan"));
    });
}

#[test]
fn a_task_of_a_workflow_that_lives_elsewhere_is_not_counted() {
    // A task on board b that names a workflow with the same id in a third project.
    let other = member(TODO_B).replace("'a')", "'c')");
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "rows": { "a": [workflow("running")], "b": [other] },
    });
    with_world(world, |app| {
        app.workflows.register_engine(app.window());
        finds(app, &[]);
        pass(app);
        let asked = events(app);
        let plan = asked.iter().find(|event| event[0] == "plan").unwrap();
        assert_eq!(plan[1]["workflows"][0]["tasks"], json!([]), "{plan}");
    });
}
