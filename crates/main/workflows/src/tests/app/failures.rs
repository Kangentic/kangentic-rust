//! What the app says and keeps when a part it needs fails: the engine's writes and starts.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::{TestApp, with_world};

mod access;
mod agent;
mod passes;
mod plan_approval;
mod recovery;
mod service;
mod steps;

const WORKFLOW: &str = "flow-abcdef";
const TASK: &str = "task-0123456789";
const TODO_A: &str = "00000000-0000-4000-8000-000000000001";
const EXECUTING_A: &str = "00000000-0000-4000-8000-000000000003";
const TODO_B: &str = "00000000-0000-4000-8000-000000000008";

/// The lines this crate writes to the log.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<String>>>);

impl Lines {
    fn count(&self, part: &str) -> usize {
        let lines = self.0.lock().unwrap();
        lines.iter().filter(|line| line.contains(part)).count()
    }
}

struct Message<'a>(&'a mut String);

impl Visit for Message<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            *self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for Lines {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("kangentic_workflows")
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut text = String::new();
        event.record(&mut Message(&mut text));
        self.0.lock().unwrap().push(text);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

fn logged(work: impl FnOnce(&Lines)) {
    let lines = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    tracing::subscriber::with_default(lines.clone(), || work(&lines));
}

fn workflow(state: &str) -> String {
    format!(
        "INSERT INTO workflows (id, title, state, created_at) VALUES ('{WORKFLOW}', 'Workflow w', '{state}', 't')"
    )
}

/// A task of the workflow, which lives in project `a`.
fn member(column_id: &str) -> String {
    format!(
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id, workflow_project_id) \
         VALUES ('{TASK}', 'Build it', 7, '{column_id}', 0, 't', 't', '{WORKFLOW}', 'a')"
    )
}

fn refusing(name: &str, action: &str) -> String {
    format!("CREATE TRIGGER {name} BEFORE {action} BEGIN SELECT RAISE(ABORT, 'refused'); END")
}

fn start_in(project_id: &str, column_id: &str) -> Value {
    json!({
        "kind": "start", "workflowId": WORKFLOW, "homeProjectId": "a", "projectId": project_id,
        "taskId": TASK, "toSwimlaneId": column_id, "takesSlot": false,
    })
}

/// What the next pass of the engine finds.
fn finds(app: &TestApp, intents: &[Value]) {
    let plan = json!(["plan", { "rooms": [] }, intents]);
    app.fake.expect_plans(Some(&VecDeque::from([plan])));
}

/// Lets the engine make its pass.
fn pass(app: &TestApp) {
    app.tick(1000.0);
    app.settle();
}

/// What was asked of the app since the last look.
fn events(app: &TestApp) -> Vec<Value> {
    app.settle();
    app.fake.log.0.take()
}

fn reports(events: &[Value], stage: &str) -> usize {
    events
        .iter()
        .filter(|event| event[0] == "report" && event[1] == stage)
        .count()
}

fn text_of(app: &TestApp, sql: &str) -> Option<String> {
    let database = app.fake.open("a");
    database.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn a_completion_that_cannot_be_written_is_reported_and_announced_to_nobody() {
    let rows = [workflow("running"), refusing("keep", "UPDATE ON workflows")];
    let world = json!({ "rows": { "a": rows } });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            finds(
                app,
                &[json!({ "kind": "complete", "workflowId": WORKFLOW, "homeProjectId": "a" })],
            );
            pass(app);
            let asked = events(app);
            assert_eq!(reports(&asked, "complete"), 1, "{asked:?}");
            assert!(asked.iter().all(|event| event[1] != "workflow:completed"));
            assert_eq!(
                lines.count("Could not complete workflow flow-abc: refused"),
                1
            );
        });
        let state = text_of(app, "SELECT state FROM workflows");
        assert_eq!(state.as_deref(), Some("running"));
    });
}

#[test]
fn links_that_cannot_be_dropped_are_reported_once_and_dropped_later() {
    let link = |id: &str, blocker: &str| {
        format!(
            "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at) \
             VALUES ('{id}', '{WORKFLOW}', 'a', '{blocker}', 'a', 'waits', 't')"
        )
    };
    let rows = [
        workflow("running"),
        link("one", "gone-1"),
        link("two", "gone-2"),
        refusing("keep", "DELETE ON task_links"),
    ];
    let removed = |blocker: &str| {
        json!({
            "blockerProjectId": "a", "blockerTaskId": blocker,
            "blockedProjectId": "a", "blockedTaskId": "waits",
        })
    };
    let drop_them = json!({
        "kind": "drop-links", "workflowId": WORKFLOW, "homeProjectId": "a",
        "links": [removed("gone-1"), removed("gone-2")],
    });
    let world = json!({ "rows": { "a": rows }, "turns": { "idlePasses": true } });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            finds(app, std::slice::from_ref(&drop_them));
            pass(app);
            app.workflows.wake_engine(None);
            finds(app, std::slice::from_ref(&drop_them));
            pass(app);
            let asked = events(app);
            assert_eq!(reports(&asked, "drop_links"), 1, "{asked:?}");
            assert!(asked.iter().all(|event| event[0] != "board"));
            assert_eq!(
                lines.count("Could not drop the links to removed tasks of workflow flow-abc"),
                1
            );

            app.fake
                .open("a")
                .execute_batch("DROP TRIGGER keep")
                .unwrap();
            app.workflows.wake_engine(None);
            finds(app, std::slice::from_ref(&drop_them));
            pass(app);
            // A change is told a moment later, with what changed meanwhile.
            app.tick(1000.0);
            let asked = events(app);
            assert_eq!(asked.iter().filter(|event| event[0] == "board").count(), 1);
            assert!(asked.iter().any(|event| event[1] == "workflow:changed"));
            assert_eq!(
                lines.count("Dropped 2 links to removed tasks of workflow flow-abc"),
                1
            );
        });
    });
}

#[test]
fn a_wait_for_reopened_tasks_that_are_all_gone_is_forgotten_and_the_workflow_stays_paused() {
    let stored = format!(
        "UPDATE workflows SET reopened_tasks = '[{{\"taskId\":\"{TASK}\",\"displayId\":7,\"reopenedAt\":\"t\"}}]'"
    );
    let forget = json!({
        "kind": "resume-reopened", "workflowId": WORKFLOW, "homeProjectId": "a",
        "taskIds": [], "waitedOn": [],
    });
    let rows = [
        workflow("paused"),
        stored,
        refusing("keep", "UPDATE ON workflows"),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            finds(app, std::slice::from_ref(&forget));
            pass(app);
            assert_eq!(reports(&events(app), "reopen_forget"), 1);
            assert!(text_of(app, "SELECT reopened_tasks FROM workflows").is_some());

            app.fake
                .open("a")
                .execute_batch("DROP TRIGGER keep")
                .unwrap();
            app.workflows.wake_engine(None);
            finds(app, std::slice::from_ref(&forget));
            pass(app);
            assert_eq!(text_of(app, "SELECT reopened_tasks FROM workflows"), None);
            assert_eq!(
                text_of(app, "SELECT state FROM workflows").as_deref(),
                Some("paused")
            );
            assert_eq!(
                lines.count("No reopened task of flow-abc is still in it; it stays paused"),
                1
            );
        });
    });
}

#[test]
fn a_resume_after_reopened_tasks_that_fails_is_tried_again_later_each_time() {
    let waited = json!({ "taskId": TASK, "displayId": 7, "reopenedAt": "t" });
    let rows = [
        workflow("paused"),
        member(TODO_A),
        format!("UPDATE workflows SET reopened_tasks = '[{waited}]'"),
        refusing("keep", "UPDATE ON workflows"),
    ];
    let resume = json!({
        "kind": "resume-reopened", "workflowId": WORKFLOW, "homeProjectId": "a",
        "taskIds": [TASK], "waitedOn": [waited],
    });
    with_world(json!({ "rows": { "a": rows } }), |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            finds(app, std::slice::from_ref(&resume));
            pass(app);
            assert_eq!(reports(&events(app), "reopen_resume"), 1);
            let first = "Could not resume workflow flow-abc after its reopened tasks (attempt 1, retrying in 30s): refused";
            assert_eq!(lines.count(first), 1);

            finds(app, std::slice::from_ref(&resume));
            app.tick(30_000.0);
            app.settle();
            pass(app);
            assert_eq!(lines.count("(attempt 2, retrying in 60s)"), 1);
        });
    });
}

#[test]
fn a_start_that_fails_names_the_task_and_when_it_is_tried_again() {
    let rows = [workflow("running"), member(TODO_A)];
    let world = json!({ "rows": { "a": rows }, "turns": { "moveFails": "no room" } });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            finds(app, &[start_in("a", TODO_A)]);
            pass(app);
            let line = "Start of task task-012 failed (attempt 1, retrying in 30s): no room";
            assert_eq!(lines.count(line), 1);
        });
        let failed = app.workflows.engine().unwrap().failed_start("a", TASK);
        assert_eq!(failed.map(|failed| failed.attempts), Some(1));
    });
}

#[test]
fn a_start_that_a_pause_stops_is_no_failure() {
    let rows = [workflow("running"), member(TODO_A)];
    let world = json!({
        "rows": { "a": rows }, "turns": { "moveFails": "stopped" },
        "during": { "move": [["sql", "a", "UPDATE workflows SET state = 'paused'"]] },
    });
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.register_engine(app.window());
            finds(app, &[start_in("a", TODO_A)]);
            pass(app);
            assert_eq!(
                lines.count("Start of task task-012 stopped: its workflow was paused"),
                1
            );
            assert_eq!(lines.count("failed (attempt"), 0);
        });
        assert_eq!(reports(&events(app), "start"), 0);
        assert!(
            app.workflows
                .engine()
                .unwrap()
                .failed_start("a", TASK)
                .is_none()
        );
    });
}

/// The board of project `b`, whose task belongs to a workflow of project `a`.
fn two_boards(turns: &Value) -> Value {
    let mut turns = turns.clone();
    // A failed start wakes the engine again, and these tests do not count how often.
    turns["idlePasses"] = json!(true);
    json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "rows": { "a": [workflow("running")], "b": [member(TODO_B)] },
        "turns": turns,
    })
}

#[test]
fn a_start_that_fails_on_a_board_that_is_gone_by_then_tells_nobody_about_a_task() {
    let turns = json!({ "moveFails": "no room" });
    let mut world = two_boards(&turns);
    world["during"] = json!({ "move": [["set", { "gone": ["b"] }]] });
    with_world(world, |app| {
        app.workflows.register_engine(app.window());
        finds(app, &[start_in("b", TODO_B)]);
        pass(app);
        let asked = events(app);
        assert!(
            asked.iter().all(|event| event[0] != "start-blocked"),
            "{asked:?}"
        );
        assert_eq!(reports(&asked, "start_failure_notice"), 0);
        assert_eq!(reports(&asked, "start"), 1);
    });
}

#[test]
fn a_task_whose_column_is_gone_by_then_is_not_started() {
    let rows = [workflow("running"), member(TODO_A)];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        app.workflows.register_engine(app.window());
        finds(app, &[start_in("a", TODO_A)]);
        app.fake
            .open("a")
            .execute_batch("PRAGMA foreign_keys = OFF; UPDATE tasks SET swimlane_id = 'gone'")
            .unwrap();
        pass(app);
        let asked = events(app);
        let is_said = |event: &Value| event[0] == "move" || event[0] == "report";
        assert!(!asked.iter().any(is_said), "{asked:?}");
    });
}

/// It went to the To Do of another board since the pass looked at it, and the start names a column of the first one.
#[test]
fn a_task_that_went_to_another_board_by_then_is_not_started() {
    let rows = [
        "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't'); \
         INSERT INTO swimlanes (id, board_id, name, role, position, created_at) VALUES ('bugs-todo', 'bugs', 'To Do', 'todo', 0, 't')"
            .to_owned(),
        workflow("running"),
        member(TODO_A),
    ];
    let started = |goes: bool| {
        let mut moves = 0;
        with_world(json!({ "rows": { "a": rows.clone() } }), |app| {
            app.workflows.register_engine(app.window());
            finds(app, &[start_in("a", EXECUTING_A)]);
            if goes {
                let sql = "UPDATE tasks SET swimlane_id = 'bugs-todo'";
                app.fake.open("a").execute_batch(sql).unwrap();
            }
            pass(app);
            let asked = events(app);
            moves = asked.iter().filter(|event| event[0] == "move").count();
        });
        moves
    };
    assert_eq!(started(false), 1);
    assert_eq!(started(true), 0);
}

/// Makes the engine try one start `attempts` times. At the seventh it has failed for half an hour and counts as stalled.
/// `before_the_stall` runs before that attempt.
fn fail_for_half_an_hour(app: &TestApp, attempts: u32, before_the_stall: impl FnOnce()) {
    app.workflows.register_engine(app.window());
    finds(app, &[start_in("b", TODO_B)]);
    pass(app);
    let mut before_the_stall = Some(before_the_stall);
    for attempt in 2..=attempts {
        if attempt == 7 {
            let failed = app.workflows.engine().unwrap().failed_start("b", TASK);
            assert_eq!(failed.map(|failed| failed.attempts), Some(6));
            before_the_stall.take().unwrap()();
        }
        finds(app, &[start_in("b", TODO_B)]);
        app.tick(300_000.0);
        app.settle();
        pass(app);
    }
}

#[test]
fn a_board_that_cannot_be_read_is_reported_when_a_start_on_it_fails_and_keeps_failing() {
    with_world(two_boards(&json!({ "closed": ["b"] })), |app| {
        logged(|lines| {
            fail_for_half_an_hour(app, 10, || {});
            let failed = app.workflows.engine().unwrap().failed_start("b", TASK);
            assert_eq!(failed.map(|failed| failed.attempts), Some(10));
            let asked = events(app);
            // Once for the first failure, and once when it counts as stalled.
            assert_eq!(reports(&asked, "start_failure_notice"), 2, "{asked:?}");
            assert_eq!(lines.count("Could not report a failed start"), 1);
            assert_eq!(
                lines.count("Could not report a start that keeps failing"),
                1
            );
        });
    });
}

#[test]
fn a_task_that_was_deleted_is_not_announced_as_stalled() {
    with_world(two_boards(&json!({ "moveFails": "no room" })), |app| {
        fail_for_half_an_hour(app, 7, || {
            let delete = vec![json!("sql"), json!("b"), json!("DELETE FROM tasks")];
            app.fake
                .during
                .borrow_mut()
                .insert("move".to_owned(), vec![delete]);
        });
        // The attempt that would count it as stalled was made: its move is what deleted the task.
        let database = app.fake.open("b");
        let left: i64 = database
            .query_row("SELECT COUNT(*) FROM tasks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        let asked = events(app);
        assert!(asked.iter().all(|event| event[1] != "workflow:stalled"));
        assert_eq!(reports(&asked, "start_failure_notice"), 0);
    });
}
