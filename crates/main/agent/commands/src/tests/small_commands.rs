//! What single commands answer where no recording goes.

use kangentic_db_repositories::RepositoryError;
use kangentic_workflows::WorkflowError;
use serde_json::{Map, Value, json};
use tracing_subscriber::layer::SubscriberExt as _;

use super::workflow_calls::Lines;
use super::world::{answers, answers_in};
use crate::commands::COMMANDS;
use crate::error::CommandError;

const TODO: &str = "00000000-0000-4000-8000-000000000001";

fn state(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

fn task_row(id: &str, number: u32) -> String {
    format!(
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
         VALUES ('{id}', 'Task {id}', {number}, '{TODO}', {number}, 't', 't')"
    )
}

/// What a command says, whether it did it, said no or failed.
fn said(answer: &Value) -> &str {
    let text = answer.get("message").or_else(|| answer.get("error"));
    text.unwrap_or(answer).as_str().unwrap()
}

#[test]
fn a_file_that_cannot_be_attached_is_named_with_the_reason() {
    let not_a_path = json!({ "title": "one", "attachments": [{ "filePath": 5 }] });
    let large = json!({ "title": "two", "attachments": [{ "filePath": "/src/large.bin" }] });
    let disk = json!({
        "disk": { "/src/large.bin": { "text": "x", "times": 52_428_801, "end": "" } },
    });
    let here = answers_in(
        state(disk),
        &[("create_task", not_a_path.clone()), ("create_task", large)],
    );
    assert!(
        said(&here[0]).contains("Received type number (5)"),
        "{}",
        said(&here[0])
    );
    assert!(
        said(&here[1]).contains("File too large (50MB)"),
        "{}",
        said(&here[1])
    );

    // The same from an agent on a host: no host is asked for what is no path.
    let remote = json!({
        "remote": { "hostId": "host-1", "path": "/home/dev/a" },
        "host": { "listening": [] },
    });
    let there = answers_in(state(remote), &[("create_task", not_a_path)]);
    assert!(
        said(&there[0]).contains("Received type number (5)"),
        "{}",
        said(&there[0])
    );
}

/// What an agent sends is logged by its sizes, so that a long text never goes to the log.
#[test]
fn what_a_change_was_asked_with_is_logged_by_its_sizes() {
    let lines = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(lines.clone()));
    answers(&[
        (
            "create_backlog_task",
            json!({ "title": "t", "description": "kept", "labels": ["x"] }),
        ),
        (
            "update_backlog_item",
            json!({ "itemId": "none", "description": "kept!" }),
        ),
        (
            "update_task",
            json!({ "taskId": "99", "description": "kept!!" }),
        ),
    ]);
    let lines = lines.0.lock().unwrap();
    let line = |command: &str| {
        let start = format!("[{command}] received args");
        lines
            .iter()
            .find(|line| line.contains(&start))
            .unwrap()
            .clone()
    };
    for (command, length) in [
        ("create_backlog_task", "descriptionLength 4, labels [\"x\"]"),
        ("update_backlog_item", "descriptionLength 5, labels null"),
        (
            "update_task",
            "descriptionLength 6, descriptionEditsCount null, appendLength null, labels null",
        ),
    ] {
        let line = line(command);
        assert!(line.contains(length), "{line}");
        assert!(!line.contains("kept"), "{line}");
    }
}

/// Read as no artifacts, the task would move on and leave them behind.
#[test]
fn artifacts_that_cannot_be_listed_fail_the_question_whether_a_task_may_move() {
    let shut = state(json!({
        "rows": { "a": [task_row("t1", 1)] },
        "noList": "/a/.kangentic/artifacts/t1",
    }));
    let told = answers_in(
        shut,
        &[("local_artifacts_move_refusal", json!({ "taskId": "t1" }))],
    );
    // The second text is that of a refusal, which is an answer and no failure.
    assert!(
        told[0].as_str().is_some_and(|said| {
            said.contains("scandir") && !said.contains("could not be checked")
        }),
        "{told:?}"
    );
}

/// The artifacts would stay behind, so the user is not even asked. Their folder counts, because the list in the row
/// can be older.
#[test]
fn a_task_whose_row_knows_nothing_of_its_artifacts_is_not_offered_for_a_move() {
    let world = state(json!({
        "rows": { "a": [
            task_row("t1", 1),
            "CREATE TRIGGER old AFTER UPDATE OF local_artifacts ON tasks
             BEGIN UPDATE tasks SET local_artifacts = '[]' WHERE id = NEW.id; END",
        ] },
        "caller": { "callerTaskId": "t1", "callerSessionId": "s1-session" },
        "disk": { "/src/plan/a.html": "<h1>One</h1>" },
    }));
    let save = json!({ "path": "/src/plan/a.html", "name": "Card links review" });
    let told = answers_in(
        world,
        &[
            ("artifact_save", save),
            ("local_artifacts_move_refusal", json!({ "taskId": "t1" })),
            ("describe_project_move", json!({ "taskId": "t1" })),
        ],
    );
    assert!(
        told[1].to_string().contains("has local artifacts"),
        "{told:?}"
    );
    assert_eq!(told[2], json!({ "error": told[1] }), "{told:?}");
}

#[test]
fn a_task_without_a_conversation_says_no_more_than_that() {
    let told = answers(&[
        ("create_task", json!({ "title": "one" })),
        ("get_transcript", json!({ "taskId": "1" })),
    ]);
    assert_eq!(said(&told[1]), "No session found for this task.");
}

/// A database that cannot be read fails the command. It never reads as a session that is not there.
#[test]
fn a_session_that_cannot_be_looked_for_is_a_failure() {
    let broken = json!({ "rows": { "a": ["DROP TABLE design_agent_usage"] } });
    let told = answers_in(
        state(broken),
        &[("get_session_events", json!({ "sessionId": "none" }))],
    );
    assert!(
        told[0].to_string().contains("design_agent_usage"),
        "{told:?}"
    );
}

#[test]
fn a_profile_whose_tasks_cannot_be_counted_fails_with_the_databases_words() {
    let broken = json!({
        "profiles": [{ "id": "p", "name": "Fast", "columns": {} }],
        "rows": { "a": ["DROP TABLE tasks"] },
    });
    let told = answers_in(
        state(broken),
        &[("delete_board_profile", json!({ "profile": "Fast" }))],
    );
    assert!(told[0].to_string().contains("no such table"), "{told:?}");
}

/// A refusal is something the caller can act on, so it must not arrive as a fault of the app.
#[test]
fn a_refusal_of_the_database_under_a_workflow_stays_a_refusal() {
    let refused = RepositoryError::Refused("No.".to_owned());
    let error = CommandError::from(WorkflowError::Repository(refused));
    assert!(
        matches!(&error, CommandError::Refused(message) if message == "No."),
        "{error}"
    );
}

/// A row that a newer version wrote is not listed as one of a known kind.
#[test]
fn an_automation_of_an_unknown_type_fails_the_list() {
    let newer = json!({ "rows": { "a": [
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, created_at, updated_at)
         VALUES ('x', '00000000-0000-4000-8000-000000000002', 'Later', 'hologram', 'enter', 0, 1, '{}', 't', 't')"
    ] } });
    let told = answers_in(
        state(newer),
        &[("list_automations", json!({ "column": "Planning" }))],
    );
    assert!(
        told[0]
            .to_string()
            .contains("has the unknown type hologram"),
        "{told:?}"
    );
}

/// The host's forwards say which ports are the host's. Without the projects, no port is called free.
#[test]
fn ports_are_not_checked_when_the_projects_cannot_be_read() {
    let broken = json!({ "rows": { "a": [task_row("t1", 1)] }, "noProjects": true });
    let told = answers_in(
        state(broken),
        &[("check_dev_ports", json!({ "taskId": "1", "ports": [5173] }))],
    );
    assert!(
        told[0].to_string().contains("The projects were not read."),
        "{told:?}"
    );
}

/// The owner can delete a task while its agent saves a page. The save is kept and answered all the same.
#[test]
fn a_task_that_goes_while_its_save_is_noted_does_not_fail_the_save() {
    let gone = json!({
        "rows": { "a": [
            task_row("t1", 1),
            "CREATE TRIGGER gone AFTER UPDATE OF local_artifacts ON tasks
             BEGIN DELETE FROM tasks WHERE id = NEW.id; END",
        ] },
        "caller": { "callerTaskId": "t1", "callerSessionId": "s1-session" },
        "disk": { "/src/plan/a.html": "<h1>One</h1>" },
    });
    let save = json!({ "path": "/src/plan/a.html", "name": "Card links review" });
    let told = answers_in(
        state(gone),
        &[("artifact_save", save), ("list_tasks", json!({}))],
    );
    assert_eq!(told[0]["success"], json!(true), "{told:?}");
    assert!(!told[1].to_string().contains("Task t1"), "{told:?}");
}

/// Each of them writes the board's file afterwards. One that looked at the board first would write the old board over what a
/// pull brought.
#[test]
fn what_changes_the_board_takes_over_its_file_before_anything_else() {
    let why = json!("The disk is gone.");
    let stops = |command: &str| {
        let world = state(json!({ "catchUpFails": why }));
        answers_in(world, &[(command, json!({}))])[0] == why
    };
    let stopped: Vec<&str> = COMMANDS
        .iter()
        .copied()
        .filter(|command| stops(command))
        .collect();
    assert_eq!(
        stopped,
        [
            "update_column",
            "create_column",
            "delete_column",
            "set_automations",
            "create_board_profile",
            "update_board_profile",
            "delete_board_profile",
        ]
    );
}
