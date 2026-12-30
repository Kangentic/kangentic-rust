//! The workflow's agent when something it needs fails, and what it is told at the wrong moment.

use std::rc::Rc;

use kangentic_database::{DatabaseError, DatabaseKind, OpenFailure, OpenStage};
use kangentic_db_repositories::RepositoryError;
use kangentic_shared_types::ActivityState;
use serde_json::{Value, json};

use super::{events, logged, refusing, reports, text_of};
use crate::tests::app::with_world;
use crate::{AgentGrid, WorkflowError};

/// A new workflow with an agent to open, in a world with these changes.
fn new_agent(changes: &Value) -> Value {
    let mut world = json!({
        "config": { "workflows": { "agent": "planner", "model": "big", "agentPrompt": "Plan." } },
        "rows": { "a": [
            "INSERT INTO workflows (id, title, state, created_at) VALUES ('w', 'W', 'draft', 't')",
        ] },
    });
    for (key, value) in changes.as_object().unwrap() {
        world[key] = value.clone();
    }
    world
}

/// A running session of the agent of workflow `w`.
fn agent_of_w(session_id: &str) -> Value {
    json!({
        "id": session_id, "taskId": "w", "projectId": "a", "workflowId": "w", "pid": 1,
        "status": "running", "shell": "sh", "cwd": "/a", "startedAt": "t", "exitCode": null,
        "resuming": false, "agentSessionId": "talk", "transient": true,
    })
}

fn count(events: &[Value], name: &str) -> usize {
    events.iter().filter(|event| event[0] == name).count()
}

#[test]
fn two_who_resume_the_agent_at_once_start_one_agent() {
    with_world(new_agent(&json!({})), |app| {
        let resume = || app.workflows.resume_agent("a", "w", AgentGrid::default());
        let (one, other) = (resume(), resume());
        let first = app.run(one).unwrap().session.unwrap();
        let second = app.run(other).unwrap().session.unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(count(&events(app), "spawn"), 1);

        // And one that runs is answered with, not started beside.
        let third = app.run(resume()).unwrap().session.unwrap();
        assert_eq!(third.id, first.id);
        assert_eq!(count(&events(app), "spawn"), 0);
    });
}

#[test]
fn a_resume_that_cannot_read_the_workflow_fails_and_starts_nothing() {
    with_world(new_agent(&json!({})), |app| {
        app.fake
            .open("a")
            .execute_batch("DROP TABLE workflows")
            .unwrap();
        let resumed = app.run(app.workflows.resume_agent("a", "w", AgentGrid::default()));
        assert!(resumed.is_err());
        let asked = events(app);
        assert_eq!(count(&asked, "preflight"), 1, "{asked:?}");
        assert_eq!(count(&asked, "spawn"), 0);
    });
}

#[test]
fn a_message_that_could_not_be_typed_to_the_agent_is_written_to_the_log() {
    let long_prompt = "x".repeat(100_000);
    let world = new_agent(&json!({
        "config": { "workflows": { "agent": "planner", "model": "big", "agentPrompt": long_prompt } },
        "agents": { "planner": { "typedFirst": true } },
        "turns": { "pasteFails": "the agent ended" },
    }));
    with_world(world, |app| {
        logged(|lines| {
            app.run(app.workflows.open_agent("a", "w", AgentGrid::default()))
                .unwrap();
            app.settle();
            let line = "The message for workflow w was not typed in: the agent ended";
            assert_eq!(lines.count(line), 1);
        });
    });
}

#[test]
fn news_of_a_session_that_is_not_there_changes_nothing() {
    with_world(new_agent(&json!({})), |app| {
        app.workflows.agent_activity("nobody", ActivityState::Idle);
        app.workflows.agent_idle_timeout("nobody");
        app.workflows
            .agent_reported_conversation("nobody", "a", "other");
        assert_eq!(events(app), Vec::<Value>::new());
    });
}

#[test]
fn only_the_workflows_own_agent_says_which_conversation_it_is_in() {
    let sessions = [agent_of_w("s"), agent_of_w("old")];
    let agents = json!({ "s": "planner", "old": "planner" });
    let world = new_agent(&json!({ "sessions": sessions, "sessionAgents": agents }));
    with_world(world, |app| {
        let stored = || text_of(app, "SELECT agent_session_id FROM workflows");
        app.workflows
            .agent_reported_conversation("old", "a", "not-mine");
        assert_eq!(stored(), None);
        app.fake
            .open("a")
            .execute_batch(&refusing("keep", "UPDATE ON workflows"))
            .unwrap();
        logged(|lines| {
            app.workflows.agent_reported_conversation("s", "a", "mine");
            let line = "Could not record the conversation the agent reported: refused";
            assert_eq!(lines.count(line), 1);
        });
        assert_eq!(reports(&events(app), "agent_conversation_record"), 1);
        app.fake
            .open("a")
            .execute_batch("DROP TRIGGER keep")
            .unwrap();
        app.workflows.agent_reported_conversation("s", "a", "mine");
        assert_eq!(stored().as_deref(), Some("mine"));
    });
}

#[test]
fn a_restart_for_new_access_waits_until_the_agent_is_idle() {
    let world = new_agent(&json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "rows": { "a": [
            "INSERT INTO workflows (id, title, state, created_at, agent_session_id, agent_cwd) VALUES ('w', 'W', 'running', 't', 'talk', '/a')",
        ] },
        "sessions": [agent_of_w("s")],
        "sessionAgents": { "s": "planner" },
        "agents": { "planner": { "readable": true } },
    }));
    with_world(world, |app| {
        app.set_activity("s", ActivityState::Thinking);
        let access = app
            .workflows
            .request_agent_project_access("a", "w", "b")
            .unwrap();
        assert_eq!(json!(access.when), json!("next-turn"));

        // It went back to work before the restart could look.
        app.set_activity("s", ActivityState::Idle);
        app.workflows.agent_activity("s", ActivityState::Idle);
        app.set_activity("s", ActivityState::Thinking);
        assert_eq!(count(&events(app), "suspend"), 0);

        app.set_activity("s", ActivityState::Idle);
        app.workflows.agent_activity("s", ActivityState::Idle);
        app.workflows.agent_activity("s", ActivityState::Idle);
        let asked = events(app);
        assert_eq!(count(&asked, "suspend"), 1, "{asked:?}");
        assert_eq!(count(&asked, "spawn"), 1);
    });
}

#[test]
fn a_closed_database_and_a_failure_of_sqlite_are_known_through_every_wrapping() {
    let busy = || {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            Some("database is locked".to_owned()),
        )
    };
    let shared = |error: WorkflowError| WorkflowError::Shared(Rc::new(error));
    assert!(shared(WorkflowError::DatabaseClosed).is_closed_connection());
    assert!(!shared(WorkflowError::Refused("no".to_owned())).is_closed_connection());

    let sqlite = [
        shared(WorkflowError::Database(DatabaseError::Sqlite(busy()))),
        WorkflowError::from(RepositoryError::Sqlite(busy())),
        WorkflowError::from(RepositoryError::Open(OpenFailure {
            database: DatabaseKind::Project,
            stage: OpenStage::Open,
            error: DatabaseError::Sqlite(busy()),
        })),
    ];
    for error in sqlite {
        assert!(error.is_sqlite(), "{error:?}");
    }
    assert!(!shared(WorkflowError::DatabaseClosed).is_sqlite());
}

#[test]
fn no_agent_is_started_for_a_project_that_left_kangentic_while_it_was_got_ready() {
    let world = new_agent(&json!({
        "projects": [{ "id": "a", "hidden": true }],
        "turns": { "shown": ["a"] },
        "during": { "shell": [["set", { "shown": [] }]] },
    }));
    with_world(world, |app| {
        let status = app
            .run(app.workflows.resume_agent("a", "w", AgentGrid::default()))
            .unwrap();
        assert_eq!(
            status.unavailable.as_deref(),
            Some("This workflow no longer exists.")
        );
        assert_eq!(count(&events(app), "spawn"), 0);
    });
}

#[test]
fn a_board_with_no_done_column_is_described_without_counting_finished_tasks() {
    let rows = [
        "DELETE FROM swimlanes WHERE role = 'done'",
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, created_at, updated_at) \
         VALUES ('r', '00000000-0000-4000-8000-000000000003', 'Ship', 'send_message', 'turn_end', 0, '{}', 't', 't')",
        // A row with a trigger of a newer version of the app is left out, as it is nowhere run.
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, created_at, updated_at) \
         VALUES ('s', '00000000-0000-4000-8000-000000000003', 'Later', 'send_message', 'someday', 1, '{}', 't', 't')",
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let text = app.workflows.describe_columns_for_planning("a");
        assert!(text.contains("Ship (when its agent ends a turn)"), "{text}");
        assert!(!text.contains("Later"), "{text}");
        assert!(!text.contains("finished tasks went through it"), "{text}");
    });
}

#[test]
fn a_first_message_goes_on_without_the_other_boards_when_one_cannot_be_asked() {
    let world = json!({ "projects": [{ "id": "a" }, { "id": "c", "at": "closed" }] });
    with_world(world, |app| {
        let input = kangentic_db_repositories::WorkflowCreateInput::default();
        let workflow = app.workflows.create_workflow("a", &input).unwrap();
        let message = app
            .workflows
            .agent_first_message("a", &workflow, "Plan it.", 0)
            .unwrap();
        assert!(message.contains("Plan it."), "{message}");
        let asked = app.fake.log.0.take();
        let reported = asked
            .iter()
            .any(|event| event[0] == "report" && event[1] == "other_boards_read");
        assert!(reported, "{asked:?}");
    });
}

#[test]
fn a_new_conversation_gets_no_saved_plan_of_a_workflow_that_is_gone() {
    with_world(json!({}), |app| {
        let input = kangentic_db_repositories::WorkflowCreateInput::default();
        let workflow = app.workflows.create_workflow("a", &input).unwrap();
        app.fake
            .open("a")
            .execute_batch("DELETE FROM workflows")
            .unwrap();
        let message = app.workflows.agent_continue_message(
            "a",
            &workflow,
            "Plan it.",
            crate::WorkflowAgentContinueReason::NotResumed,
        );
        assert_eq!(message.unwrap(), None);
    });
}
