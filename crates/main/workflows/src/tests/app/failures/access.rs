//! The workflow's agent when it cannot be started again, and when its cost or its output cannot be had.

use kangentic_shared_types::ActivityState;
use serde_json::{Value, json};

use super::{events, logged, refusing, reports, text_of};
use crate::tests::app::{TestApp, with_world};
use crate::{AgentGrid, RestartOutcome};

/// A workflow `w` whose agent has a conversation, and projects `a` and `b`.
fn world(changes: &Value) -> Value {
    let mut world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "config": { "workflows": { "agent": "planner", "model": "big", "agentPrompt": "Plan." } },
        "rows": { "a": [
            "INSERT INTO workflows (id, title, state, created_at, agent_session_id, agent_cwd, agent_name) VALUES ('w', 'W', 'running', 't', 'talk', '/a', 'planner')",
        ] },
        "agents": { "planner": { "readable": true } },
    });
    for (key, value) in changes.as_object().unwrap() {
        world[key] = value.clone();
    }
    world
}

/// The same with the agent running as session `s`.
fn running(changes: &Value) -> Value {
    let mut world = world(changes);
    world["sessions"] = json!([{
        "id": "s", "taskId": "w", "projectId": "a", "workflowId": "w", "pid": 1, "status": "running",
        "shell": "sh", "cwd": "/a", "startedAt": "t", "exitCode": null, "resuming": false,
        "agentSessionId": "talk", "transient": true,
    }]);
    world["sessionAgents"] = json!({ "s": "planner" });
    world
}

fn count(events: &[Value], name: &str) -> usize {
    events.iter().filter(|event| event[0] == name).count()
}

/// Asks for a board while the agent works, so that the restart waits for its turn to end.
fn owes_access(app: &TestApp) {
    app.set_activity("s", ActivityState::Thinking);
    app.workflows
        .request_agent_project_access("a", "w", "b")
        .unwrap();
    events(app);
}

fn ends_its_turn(app: &TestApp) {
    app.set_activity("s", ActivityState::Idle);
    app.workflows.agent_activity("s", ActivityState::Idle);
}

/// The changes of the world that stop a start, and what the log then says.
fn unstartable() -> [(Value, &'static str); 2] {
    [
        (
            json!({ "config": { "workflows": {} } }),
            "the Workflow agent setting is not complete",
        ),
        (
            json!({ "agents": { "planner": { "readable": true, "blocked": "Its MCP server is off." } } }),
            "the agent is unavailable, and its pane says why",
        ),
    ]
}

#[test]
fn an_agent_that_cannot_start_again_after_a_restart_is_said_with_why() {
    for (changes, why) in unstartable() {
        let mut world = running(&changes);
        // The row names no agent, so the settings choose.
        world["rows"]["a"] = json!([
            "INSERT INTO workflows (id, title, state, created_at, agent_session_id, agent_cwd) VALUES ('w', 'W', 'running', 't', 'talk', '/a')",
        ]);
        with_world(world, |app| {
            logged(|lines| {
                owes_access(app);
                ends_its_turn(app);
                assert_eq!(count(&events(app), "suspend"), 1);
                let line =
                    format!("Stopped to read new project access, but could not start again: {why}");
                assert_eq!(lines.count(&line), 1, "{why}");
            });
        });
    }
}

#[test]
fn a_move_to_another_account_that_cannot_start_the_agent_has_failed() {
    for (changes, why) in unstartable() {
        let mut world = running(&changes);
        world["rows"]["a"] = json!([
            "INSERT INTO workflows (id, title, state, created_at, agent_session_id, agent_cwd) VALUES ('w', 'W', 'running', 't', 'talk', '/a')",
        ]);
        with_world(world, |app| {
            logged(|lines| {
                let moved =
                    app.run(
                        app.workflows
                            .restart_agent_on("w", "other", None, || true, None),
                    );
                assert_eq!(moved.unwrap(), RestartOutcome::Failed);
                let line =
                    format!("Stopped to move to another account, but could not start again: {why}");
                assert_eq!(lines.count(&line), 1, "{why}");
            });
        });
    }
}

#[test]
fn a_restart_that_is_owed_stops_no_agent_whose_workflow_cannot_be_read() {
    let cases: [(&str, &str, Value, usize); 4] = [
        ("deleted", "DELETE FROM workflows", json!({}), 0),
        ("board gone", "", json!({ "gone": ["a"] }), 0),
        // The app closes a project's database when the project is deleted.
        ("closed", "", json!({ "shut": ["a"] }), 0),
        ("unreadable", "DROP TABLE workflows", json!({}), 1),
    ];
    for (name, sql, change, told) in cases {
        with_world(running(&json!({})), |app| {
            owes_access(app);
            app.fake.open("a").execute_batch(sql).unwrap();
            app.fake.set(&change);
            ends_its_turn(app);
            let asked = events(app);
            assert_eq!(count(&asked, "suspend"), 0, "{name}");
            assert_eq!(reports(&asked, "agent_db_read"), told, "{name}");
        });
    }
}

#[test]
fn a_restart_that_is_owed_is_dropped_when_the_user_paused_the_agent() {
    with_world(running(&json!({})), |app| {
        owes_access(app);
        app.run(app.workflows.pause_agent("w")).unwrap();
        events(app);
        ends_its_turn(app);
        let asked = events(app);
        assert_eq!(count(&asked, "spawn"), 0, "{asked:?}");
    });
}

#[test]
fn a_pause_pressed_while_the_agent_starts_stops_nothing_that_already_ended() {
    let changes = json!({
        "turns": { "spawnExits": true },
        "during": { "spawn": [["pause", "w"]] },
    });
    with_world(world(&changes), |app| {
        app.run(app.workflows.resume_agent("a", "w", AgentGrid::default()))
            .unwrap();
        let asked = events(app);
        assert_eq!(count(&asked, "spawn"), 1, "{asked:?}");
        assert_eq!(count(&asked, "suspend"), 0, "{asked:?}");
    });
}

/// Resumes the agent, and answers the session it was given.
fn resumed(app: &TestApp) -> String {
    let status = app
        .run(app.workflows.resume_agent("a", "w", AgentGrid::default()))
        .unwrap();
    events(app);
    status.session.unwrap().id
}

/// The resumed CLI ends at once with an error.
fn ends_with_an_error(app: &TestApp, session_id: &str) {
    app.set_exited(session_id);
    app.workflows.agent_exited(session_id, 1, false);
}

fn fails_to_resume() -> Value {
    json!({ "agents": { "planner": { "startFails": true } } })
}

#[test]
fn an_agent_whose_conversation_is_gone_starts_a_new_one() {
    with_world(world(&fails_to_resume()), |app| {
        logged(|lines| {
            let session = resumed(app);
            ends_with_an_error(app, &session);
            assert_eq!(count(&events(app), "spawn"), 1);
            let line = "Resume of w found no conversation; starting a new one.";
            assert_eq!(lines.count(line), 1);
        });
    });
}

#[test]
fn an_agent_that_cannot_start_over_says_why() {
    with_world(world(&fails_to_resume()), |app| {
        logged(|lines| {
            let session = resumed(app);
            let keep = refusing(
                "keep",
                "UPDATE OF agent_session_id ON workflows WHEN NEW.agent_session_id IS NOT NULL",
            );
            app.fake.during.borrow_mut().insert(
                "spawn".to_owned(),
                vec![vec![json!("sql"), json!("a"), json!(keep)]],
            );
            ends_with_an_error(app, &session);
            app.settle();
            assert_eq!(lines.count("Could not start over: refused"), 1);
        });
    });
}

#[test]
fn an_agent_is_not_started_over_when_what_went_wrong_cannot_be_told() {
    for case in ["board gone", "agent unknown", "another agent", "no output"] {
        with_world(world(&fails_to_resume()), |app| {
            let session = resumed(app);
            match case {
                "board gone" => app.fake.set(&json!({ "gone": ["a"] })),
                "agent unknown" => app.fake.session_agents.borrow_mut().clear(),
                "another agent" => {
                    app.fake
                        .session_agents
                        .borrow_mut()
                        .insert(session.clone(), "ghost".to_owned());
                }
                _ => app.fake.set(&json!({ "scrollbackFails": true })),
            }
            ends_with_an_error(app, &session);
            assert_eq!(count(&events(app), "spawn"), 0, "{case}");
            app.fake.set(&json!({ "gone": [] }));
            let kept = text_of(app, "SELECT agent_session_id FROM workflows");
            assert_eq!(kept.as_deref(), Some("talk"), "{case}");
        });
    }
}

#[test]
fn the_turns_of_an_agent_are_counted_for_the_conversation_its_workflow_has() {
    let mut without = running(&json!({}));
    without["sessions"][0]["agentSessionId"] = Value::Null;
    with_world(without, |app| {
        app.workflows.agent_idle_timeout("s");
        let asked = events(app);
        let counted = asked.iter().find(|event| event[0] == "retrieval").unwrap();
        assert_eq!(counted[2]["agentSessionId"], "talk", "{asked:?}");
    });

    // A session with no folder has no transcript to count.
    let mut nowhere = running(&json!({}));
    nowhere["sessions"][0]["cwd"] = json!("");
    with_world(nowhere, |app| {
        app.workflows.agent_idle_timeout("s");
        assert_eq!(count(&events(app), "retrieval"), 0);
    });
}

#[test]
fn a_turn_that_cannot_be_counted_or_paid_for_is_said() {
    let changes = json!({ "fails": ["index"], "turns": { "captureFails": "no disk" } });
    with_world(running(&changes), |app| {
        logged(|lines| {
            app.workflows.agent_exited("s", 1, false);
            let asked = events(app);
            assert_eq!(reports(&asked, "agent_db_write"), 1, "{asked:?}");
            let line = "Could not record the agent's turn tokens for s: No index.";
            assert_eq!(lines.count(line), 1);
        });
    });
}

#[test]
fn a_queued_agent_is_neither_working_nor_paused() {
    let mut waits = running(&json!({}));
    waits["sessions"][0]["status"] = json!("queued");
    with_world(waits, |app| {
        assert!(app.workflows.agent_summary("w").is_none());
    });
}

#[test]
fn an_agent_is_not_opened_over_a_workflow_that_cannot_be_read() {
    with_world(world(&json!({})), |app| {
        app.fake
            .open("a")
            .execute_batch("DROP TABLE workflows")
            .unwrap();
        let opened = app.run(app.workflows.open_agent("a", "w", AgentGrid::default()));
        assert!(opened.is_err());
        assert_eq!(count(&events(app), "spawn"), 0);
    });
}

#[test]
fn a_move_to_another_account_waits_while_the_board_cannot_be_asked() {
    with_world(running(&json!({})), |app| {
        app.fake.set(&json!({ "gone": ["a"] }));
        let moved = app.run(
            app.workflows
                .restart_agent_on("w", "other", None, || true, None),
        );
        assert_eq!(moved.unwrap(), RestartOutcome::Deferred);
        assert_eq!(count(&events(app), "suspend"), 0);
    });
}

#[test]
fn the_files_of_an_ended_agent_are_removed_only_where_it_is_known_they_are() {
    let folder = "/x/.kangentic/sessions/w";
    // A project that is gone: the files are in the folder the agent ran in.
    let mut moved = running(&json!({ "folders": [folder] }));
    moved["sessions"][0]["projectId"] = json!("left");
    moved["sessions"][0]["cwd"] = json!("/x");
    with_world(moved, |app| {
        app.run(app.workflows.end_agent("w"));
        assert!(!app.has_folder(folder));
    });

    // A project that cannot be asked for: nobody knows, so the files stay.
    let mut unknown = running(&json!({ "folders": [folder], "fails": ["project"] }));
    unknown["sessions"][0]["cwd"] = json!("/x");
    with_world(unknown, |app| {
        app.run(app.workflows.end_agent("w"));
        assert!(app.has_folder(folder));
    });
}
