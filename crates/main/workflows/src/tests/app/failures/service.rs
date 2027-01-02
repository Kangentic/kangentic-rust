//! What a person or an agent does with a workflow when a board cannot be read or written. It says so, and the
//! workflow is left as it was.

use kangentic_db_repositories::WorkflowCreateInput;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use serde_json::{Value, json};

use super::{
    TASK, TODO_A, TODO_B, WORKFLOW, events, logged, member, refusing, reports, text_of, workflow,
};
use crate::tests::app::{TestApp, with_world};
use crate::{
    LinkEndSelector, LinkedTasksInput, PauseOptions, PlanInput, ReleasedWorkflowTask, ReopenRecord,
    TaskOnBoard, TaskRoute, ViewTaskInput, WorkflowMove,
};

/// The nth column of a board that has no role, from the left.
fn plain_column(nth: usize) -> String {
    format!("(SELECT id FROM swimlanes WHERE role IS NULL ORDER BY position LIMIT 1 OFFSET {nth})")
}

fn todo_column() -> String {
    "(SELECT id FROM swimlanes WHERE role = 'todo')".to_owned()
}

/// A task of the workflow of project `a`. `column` is SQL.
fn task(id: &str, number: u32, column: &str) -> String {
    format!(
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id, workflow_project_id) \
         VALUES ('{id}', 'Task {id}', {number}, {column}, {number}, 't', 't', '{WORKFLOW}', 'a')"
    )
}

fn link(blocker: &str, blocked: &str) -> String {
    format!(
        "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at) \
         VALUES ('{blocker}-{blocked}', '{WORKFLOW}', 'a', '{blocker}', 'a', '{blocked}', 't')"
    )
}

fn end(task: &str) -> LinkEndSelector {
    LinkEndSelector {
        task: task.to_owned(),
        project: Some("a".to_owned()),
    }
}

fn execute(app: &TestApp, project_id: &str, sql: &str) {
    app.fake.open(project_id).execute_batch(sql).unwrap();
}

fn count_of(app: &TestApp, sql: &str) -> i64 {
    let database = app.fake.open("a");
    database.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn a_leftover_task_that_cannot_be_deleted_is_named_with_why() {
    let world = json!({ "turns": { "deleteFails": { (TASK): "in use" } } });
    with_world(world, |app| {
        logged(|lines| {
            let released = ReleasedWorkflowTask {
                project_id: "a".to_owned(),
                task_id: TASK.to_owned(),
                display_id: 7.0.into(),
                other_project: None,
                never_started: true,
            };
            let deletion = app.run(app.workflows.delete_never_started(vec![released]));
            assert!(deletion.deleted.is_empty() && deletion.kept.is_empty());
            assert_eq!(deletion.failed.len(), 1);
            assert_eq!(deletion.failed[0].reason, "in use");
            let line = "Could not delete task task-012, which never started: in use";
            assert_eq!(lines.count(line), 1);
        });
    });
}

#[test]
fn only_a_task_that_still_waits_is_told_that_its_blocker_left() {
    let rows = [
        workflow("running"),
        task("one", 1, &todo_column()),
        task("two", 2, &plain_column(0)),
        link("one", "two"),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let removed = app
            .workflows
            .remove_from_workflow("a", WORKFLOW, &end("1"))
            .unwrap();
        assert!(removed.freed.is_empty(), "{:?}", removed.freed);
        assert!(removed.still_waiting.is_empty());
        assert_eq!(count_of(app, "SELECT COUNT(*) FROM task_links"), 0);
    });
}

#[test]
fn a_task_that_is_deleted_while_it_goes_back_is_answered_as_gone() {
    let rows = [workflow("paused"), task("one", 1, &plain_column(0))];
    let world = json!({
        "rows": { "a": rows },
        "during": { "move": [["sql", "a", "DELETE FROM tasks"]] },
    });
    with_world(world, |app| {
        let sent = app.run(app.workflows.send_task_to_todo("a", WORKFLOW, &end("1")));
        assert_eq!(
            sent.unwrap_err().to_string(),
            "No task \"#1\" on that board."
        );
    });
}

#[test]
fn a_link_that_cannot_be_made_says_why_and_changes_nothing() {
    let rows = [
        workflow("running"),
        task("one", 1, &todo_column()),
        task("two", 2, &todo_column()),
        refusing("keep", "INSERT ON task_links"),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let linked = |blocker: &str| LinkedTasksInput {
            blocker: end(blocker),
            blocked: end("2"),
        };
        let unknown = app.workflows.link_tasks("a", WORKFLOW, &linked("999"));
        assert_eq!(
            unknown.unwrap_err().to_string(),
            "No task \"999\" on that board."
        );
        let revision = "SELECT revision FROM workflows";
        let before = count_of(app, revision);
        let refused = app.workflows.link_tasks("a", WORKFLOW, &linked("1"));
        assert_eq!(refused.unwrap_err().to_string(), "refused");
        assert_eq!(count_of(app, revision), before);
    });
}

#[test]
fn a_route_cannot_end_before_the_column_the_task_works_in() {
    let rows = [workflow("running"), task("one", 1, &plain_column(1))];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let columns = app.columns("a");
        let task = app.task("a", "one");
        let current = columns
            .iter()
            .find(|column| column.id == task.swimlane_id)
            .unwrap();
        let earlier = columns
            .iter()
            .filter(|column| column.role.is_none() && column.id != current.id)
            .find(|column| column.position.get() < current.position.get())
            .unwrap();
        let route = TaskRoute {
            last: Some(earlier.id.clone()),
            ..TaskRoute::default()
        };
        // A route that leaves out the column the task is in changes a step it has reached.
        let on_board = TaskOnBoard {
            project_id: "a",
            task_id: "one",
        };
        let cut = app
            .workflows
            .set_task_route_by_ids("a", WORKFLOW, on_board, &route);
        assert_eq!(
            cut.unwrap_err().to_string(),
            format!(
                "#1 has reached {}. Only the columns after it can change.",
                current.name
            )
        );
        // A task whose route already ends before its column is told that it is past the end.
        execute(
            app,
            "a",
            &format!(
                "UPDATE tasks SET route_last_swimlane_id = '{}' WHERE id = 'one'",
                earlier.id
            ),
        );
        let on_board = TaskOnBoard {
            project_id: "a",
            task_id: "one",
        };
        let set = app
            .workflows
            .set_task_route_by_ids("a", WORKFLOW, on_board, &route);
        assert_eq!(
            set.unwrap_err().to_string(),
            format!(
                "#1 is already past {}. Its route can only end at or after {}.",
                earlier.name, current.name
            )
        );

        // And a route that cannot be written is the caller's to hear of.
        execute(app, "a", "UPDATE tasks SET route_last_swimlane_id = NULL");
        execute(app, "a", &refusing("keep", "UPDATE ON tasks"));
        let on_board = TaskOnBoard {
            project_id: "a",
            task_id: "one",
        };
        let whole =
            app.workflows
                .set_task_route_by_ids("a", WORKFLOW, on_board, &TaskRoute::default());
        assert_eq!(whole.unwrap_err().to_string(), "refused");
    });
}

#[test]
fn a_pause_names_the_tasks_whose_agent_did_not_stop() {
    let rows = [workflow("running"), task(TASK, 7, &plain_column(0))];
    let world = json!({
        "rows": { "a": rows },
        "turns": { "pauseFails": { (TASK): "host gone" } },
    });
    with_world(world, |app| {
        logged(|lines| {
            let paused = app
                .run(
                    app.workflows
                        .pause_workflow("a", WORKFLOW, "a test", PauseOptions::default()),
                )
                .unwrap();
            assert_eq!(paused.report.failed.len(), 1);
            assert_eq!(lines.count("Could not pause #7: host gone"), 1);
            assert_eq!(lines.count("1 failed (#7)"), 1);
        });
        let state = text_of(app, "SELECT state FROM workflows");
        assert_eq!(state.as_deref(), Some("paused"));
    });
}

#[test]
fn a_workflow_in_a_state_of_a_newer_version_counts_as_paused() {
    with_world(json!({ "rows": { "a": [workflow("later")] } }), |app| {
        let paused =
            app.run(
                app.workflows
                    .pause_workflow("a", WORKFLOW, "a test", PauseOptions::default()),
            );
        assert_eq!(
            paused.unwrap_err().to_string(),
            "\"Workflow w\" is paused, so there is nothing to pause."
        );
        assert_eq!(
            text_of(app, "SELECT state FROM workflows").as_deref(),
            Some("later")
        );
    });
}

/// A new workflow with a plan of one task, which was planned from a task in To Do.
fn planned_from_a_task(app: &TestApp) -> String {
    execute(
        app,
        "a",
        &format!(
            "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at) \
             VALUES ('source', 'Plan it', 1, {}, 0, 't', 't')",
            todo_column()
        ),
    );
    let input = WorkflowCreateInput {
        title: Some("W".to_owned()),
        brief: None,
        source_task_id: Some("source".to_owned()),
    };
    let created = app.workflows.create_workflow("a", &input).unwrap();
    let plan: PlanInput =
        serde_json::from_value(json!({ "tasks": [{ "key": "one", "title": "One" }], "links": [] }))
            .unwrap();
    app.workflows.save_plan("a", &created.id, &plan).unwrap();
    created.id
}

#[test]
fn a_start_whose_source_task_does_not_move_still_starts_and_says_so() {
    with_world(json!({ "turns": { "moveFails": "no room" } }), |app| {
        logged(|lines| {
            let id = planned_from_a_task(app);
            // A link to a key that no task of the plan has, as a newer version may write, is left out.
            execute(
                app,
                "a",
                "UPDATE workflows SET draft_json = json_insert(draft_json, '$.links[#]', \
                 json('{\"blocker\":\"ghost\",\"blocked\":\"one\"}'))",
            );
            events(app);
            assert_eq!(app.fake.counted_starts.get(), 0);
            let started = app
                .run(app.workflows.start_workflow("a", &id, &[]))
                .unwrap();
            assert_eq!(app.fake.counted_starts.get(), 1);
            assert_eq!(started.superseded_source, None);
            assert_eq!(started.link_count, 0);
            assert_eq!(started.created_count, 1);
            assert_eq!(reports(&events(app), "start_done_move"), 1);
            let line = format!(
                "Started {}, but could not move its source task to Done: no room",
                &id[..8]
            );
            assert_eq!(lines.count(&line), 1);
        });
    });
}

#[test]
fn a_start_that_cannot_be_taken_back_names_the_board_it_stayed_on() {
    with_world(
        json!({ "projects": [{ "id": "a" }, { "id": "b" }] }),
        |app| {
            let input = WorkflowCreateInput {
                title: Some("W".to_owned()),
                brief: None,
                source_task_id: None,
            };
            let id = app.workflows.create_workflow("a", &input).unwrap().id;
            let plan: PlanInput = serde_json::from_value(json!({
                "tasks": [
                    { "key": "one", "title": "One" },
                    { "key": "two", "title": "Two", "project": "Project b" },
                ],
                "links": [],
            }))
            .unwrap();
            app.workflows.save_plan("a", &id, &plan).unwrap();
            execute(app, "b", &refusing("keep", "INSERT ON tasks"));
            execute(app, "a", &refusing("stay", "DELETE ON tasks"));
            events(app);
            logged(|lines| {
                let started = app.run(app.workflows.start_workflow("a", &id, &[]));
                assert_eq!(started.unwrap_err().to_string(), "refused");
                assert_eq!(app.fake.counted_starts.get(), 0);
                assert_eq!(reports(&events(app), "start_undo"), 1);
                let line = "Could not undo a failed Start on project a: refused";
                assert_eq!(lines.count(line), 1);
            });
            assert_eq!(count_of(app, "SELECT COUNT(*) FROM tasks"), 1);
            let state = text_of(app, "SELECT state FROM workflows");
            assert_eq!(state.as_deref(), Some("draft"));
        },
    );
}

#[test]
fn a_workflow_that_cannot_be_read_stops_no_move_and_is_reported() {
    let rows = [workflow("running"), task(TASK, 7, &todo_column())];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let task = app.task("a", TASK);
        execute(app, "a", "DROP TABLE workflows");
        logged(|lines| {
            let done = app
                .columns("a")
                .into_iter()
                .find(|column| column.role.is_some() && column.id != task.swimlane_id)
                .unwrap();
            let asked = app.workflows.check_move(WorkflowMove {
                project_id: "a",
                task: &task,
                to_swimlane_id: &done.id,
                origin: WorkflowMoveOrigin::Agent,
                mover_is_task_agent: false,
            });
            assert_eq!(asked.unwrap(), None);
            let line = format!(
                "[WORKFLOW-LOCK] Could not read workflow {WORKFLOW} for task task-012, so the move is allowed: "
            );
            assert_eq!(lines.count(&line), 1);
        });
        assert_eq!(reports(&events(app), "lock_read"), 1);
    });
}

/// Projects `a` and `b`, and a running workflow of `a` whose task lives on `b`.
fn on_two_boards(changes: &Value) -> Value {
    let mut world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "rows": { "a": [workflow("running")], "b": [member(TODO_B)] },
    });
    for (key, value) in changes.as_object().unwrap() {
        world[key] = value.clone();
    }
    world
}

#[test]
fn a_removed_host_that_cannot_pause_a_workflow_says_which_and_why() {
    with_world(on_two_boards(&json!({})), |app| {
        logged(|lines| {
            app.fake.set(&json!({ "closed": ["b"] }));
            app.run(app.workflows.pause_workflows_of_project("b"));
            let unread = "Could not read the workflows of project b, whose host is being removed: ";
            assert_eq!(lines.count(unread), 1);
            assert_eq!(reports(&events(app), "hidden_project_read"), 1);

            app.fake.set(&json!({ "closed": ["a"] }));
            app.run(app.workflows.pause_workflows_of_project("b"));
            let unpaused = "Could not pause workflow flow-abc for a removed host: ";
            assert_eq!(lines.count(unpaused), 1);
            assert_eq!(reports(&events(app), "hidden_project_pause"), 1);
        });
    });
}

#[test]
fn a_deleted_project_leaves_the_workflows_it_cannot_judge() {
    let world = on_two_boards(&json!({
        "projects": [{ "id": "a" }, { "id": "b" }, { "id": "c", "at": "gone" }],
    }));
    with_world(world, |app| {
        logged(|lines| {
            app.workflows.detach_project("b").unwrap();
            let line = "Left every workflow in place, since Project c could not be read.";
            assert_eq!(lines.count(line), 1);
        });
        assert_eq!(count_of(app, "SELECT COUNT(*) FROM workflows"), 1);
    });
}

#[test]
fn an_emptied_workflow_that_cannot_be_deleted_is_reported() {
    with_world(on_two_boards(&json!({})), |app| {
        execute(app, "a", &refusing("keep", "DELETE ON workflows"));
        logged(|lines| {
            app.workflows.detach_project("b").unwrap();
            let line = "Could not delete workflow flow-abc, left with no tasks: refused";
            assert_eq!(lines.count(line), 1);
        });
        assert_eq!(reports(&events(app), "project_delete_workflows"), 1);
        assert_eq!(count_of(app, "SELECT COUNT(*) FROM workflows"), 1);
    });
}

#[test]
fn a_reopen_that_cannot_be_taken_back_is_reported_with_its_workflow() {
    with_world(json!({}), |app| {
        app.fake.set(&json!({ "closed": ["a"] }));
        let record = ReopenRecord {
            home_project_id: "a".to_owned(),
            workflow_id: WORKFLOW.to_owned(),
            entries: Vec::new(),
        };
        logged(|lines| {
            app.run(app.workflows.undo_reopen("a", &[record]));
            let line = "Could not take back the reopen of workflow flow-abc: The database connection is not open";
            assert_eq!(lines.count(line), 1);
        });
        assert_eq!(reports(&events(app), "reopen_undo"), 1);
    });
}

#[test]
fn a_resume_after_a_reopen_says_when_it_did_not_happen() {
    let waited = json!({ "taskId": TASK, "displayId": 7, "reopenedAt": "t" });
    // Only a paused workflow waits for reopened tasks. This one has a task on a board whose host was removed.
    let rows = [
        workflow("paused"),
        format!("UPDATE workflows SET reopened_tasks = '[{waited}]'"),
    ];
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b", "hidden": true }],
        "rows": { "a": rows, "b": [member(TODO_B)] },
    });
    with_world(world, |app| {
        logged(|lines| {
            app.run(app.workflows.resume_after_reopen("a", WORKFLOW, &[], &[]))
                .unwrap();
            let changed = "The reopen wait of flow-abc changed before its resume; the next pass reads it again";
            assert_eq!(lines.count(changed), 1);
            assert!(text_of(app, "SELECT reopened_tasks FROM workflows").is_some());

            let waited_on = [serde_json::from_value(waited.clone()).unwrap()];
            app.run(
                app.workflows
                    .resume_after_reopen("a", WORKFLOW, &[], &waited_on),
            )
            .unwrap();
            let refused = "Reopened tasks of flow-abc are back in Done, but it did not resume: Workflow w has tasks on Project b, whose SSH host was removed. Add the host again to resume it.";
            assert_eq!(lines.count(refused), 1);
            assert_eq!(text_of(app, "SELECT reopened_tasks FROM workflows"), None);
            let state = text_of(app, "SELECT state FROM workflows");
            assert_eq!(state.as_deref(), Some("paused"));
        });
    });
}

#[test]
fn a_start_tells_which_tasks_in_progress_it_sends_back_before_it_does_anything() {
    let rows = [task("two", 2, &plain_column(0))];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let input = WorkflowCreateInput {
            title: Some("W".to_owned()),
            brief: None,
            source_task_id: None,
        };
        let id = app.workflows.create_workflow("a", &input).unwrap().id;
        execute(
            app,
            "a",
            "UPDATE tasks SET workflow_id = NULL, workflow_project_id = NULL",
        );
        let plan: PlanInput = serde_json::from_value(json!({
            "tasks": [{ "key": "first", "title": "First" }, { "key": "second", "title": "Second", "existingTask": "2" }],
            "links": [{ "blocker": "first", "blocked": "second" }],
        }))
        .unwrap();
        app.workflows.save_plan("a", &id, &plan).unwrap();
        events(app);

        let resets = app.workflows.tasks_a_start_resets("a", &id).unwrap();
        let resets: Vec<(&str, f64)> = resets
            .iter()
            .map(|reset| (reset.task_id.as_str(), reset.display_id.get()))
            .collect();
        assert_eq!(resets, [("two", 2.0)]);
        let asked = events(app);
        assert!(asked.iter().all(|event| event[0] != "move"), "{asked:?}");
        assert_eq!(count_of(app, "SELECT COUNT(*) FROM tasks"), 1);
    });
}

#[test]
fn a_task_that_is_deleted_during_a_start_does_not_stop_the_ones_after_it() {
    let rows = [
        task("two", 2, &plain_column(0)),
        task("three", 3, &plain_column(0)),
    ];
    let during = json!({ "move": [["sql", "a", "DELETE FROM tasks WHERE id = 'three'"]] });
    let world = json!({ "rows": { "a": rows }, "during": during });
    with_world(world, |app| {
        let input = WorkflowCreateInput::default();
        let id = app.workflows.create_workflow("a", &input).unwrap().id;
        execute(
            app,
            "a",
            "UPDATE tasks SET workflow_id = NULL, workflow_project_id = NULL",
        );
        let plan: PlanInput = serde_json::from_value(json!({
            "tasks": [
                { "key": "first", "title": "First" },
                { "key": "second", "title": "Second", "existingTask": "2" },
                { "key": "third", "title": "Third", "existingTask": "3" },
            ],
            "links": [{ "blocker": "first", "blocked": "second" }, { "blocker": "first", "blocked": "third" }],
        }))
        .unwrap();
        app.workflows.save_plan("a", &id, &plan).unwrap();
        events(app);

        let resets = ["two".to_owned(), "three".to_owned()];
        let started = app.run(app.workflows.start_workflow("a", &id, &resets));
        // The second one is still asked to go to To Do. What the start says of it afterwards names the task.
        let asked = events(app);
        let moves: Vec<&Value> = asked.iter().filter(|event| event[0] == "move").collect();
        let moved: Vec<&Value> = moves.iter().map(|event| &event[1]["taskId"]).collect();
        assert_eq!(moved, ["two", "three"], "{asked:?}");
        assert_eq!(moves[0][1]["to"], moves[1][1]["to"]);
        let why = started.unwrap_err().to_string();
        assert!(why.contains("#2"), "{why}");
    });
}

/// A plan that names the second board of project `a`.
fn plan_on_bugs(id: &str) -> String {
    let draft = json!({ "links": [], "tasks": [{
        "key": "one", "title": "One", "project_id": "a", "board_id": "bugs", "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
    }] });
    format!(
        "INSERT INTO workflows (id, title, state, created_at, draft_json) VALUES ('{id}', 'Plan {id}', 'draft', 't', '{draft}')"
    )
}

const BUGS: &str = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't'); \
     INSERT INTO swimlanes (id, board_id, name, role, position, created_at) VALUES ('bugs-todo', 'bugs', 'To Do', 'todo', 0, 't')";

#[test]
fn the_plans_on_a_board_are_found_past_a_project_that_cannot_be_read() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }, { "id": "c" }, { "id": "d" }],
        "rows": {
            "a": [BUGS, plan_on_bugs("near")],
            "b": ["ALTER TABLE workflows RENAME TO elsewhere"],
            "d": [plan_on_bugs("far")],
        },
    });
    with_world(world, |app| {
        app.fake.set(&json!({ "gone": ["c"] }));
        let plans = || app.workflows.drafts_planned_on_board("a", "bugs");
        assert_eq!(plans().unwrap(), ["Plan near", "Plan far"]);
        assert_eq!(reports(&events(app), "drafts_read"), 1);

        // Any other failure may hide a plan, so nobody hears that there is none.
        app.fake.set(&json!({ "closed": ["d"] }));
        let why = plans().unwrap_err().to_string();
        assert_eq!(why, "The database connection is not open");
    });
}

/// A plan that is missed here lets a board go while somebody plans on it, and one too many keeps it for ever.
#[test]
fn only_the_plans_that_put_a_task_on_this_board_count() {
    let plan = |id: &str, task: Value| {
        let mut planned = json!({ "key": "one", "title": "One", "skipped_swimlane_ids": [], "wait_swimlane_ids": [] });
        let members = task.as_object().unwrap().clone();
        planned.as_object_mut().unwrap().extend(members);
        let draft = json!({ "links": [], "tasks": [planned] });
        format!(
            "INSERT INTO workflows (id, title, state, created_at, draft_json) VALUES ('{id}', 'Plan {id}', 'draft', '{id}', '{draft}')"
        )
    };
    let task = "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at) VALUES ('moved', 'Moved', 1, 'bugs-todo', 0, 't', 't')";
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }],
        "rows": {
            "a": [
                BUGS, task,
                plan("1-named", json!({ "board_id": "bugs" })),
                plan("2-home", json!({})),
                plan("3-elsewhere", json!({ "project_id": "b", "board_id": "bugs" })),
                plan("4-gone", json!({ "board_id": "nothing" })),
                // It was taken in on the home board, and moved since.
                plan("5-moved", json!({ "board_id": "home-board", "existing_task_id": "moved" })),
            ],
            "b": [plan("6-here", json!({ "project_id": "a" })), plan("7-own", json!({}))],
        },
    });
    with_world(world, |app| {
        let on = |board: &str| app.workflows.drafts_planned_on_board("a", board).unwrap();
        assert_eq!(on("bugs"), ["Plan 5-moved", "Plan 1-named"]);
        let home: String = {
            let database = app.fake.open("a");
            let sql = "SELECT id FROM boards WHERE is_home = 1";
            database.query_row(sql, [], |row| row.get(0)).unwrap()
        };
        assert_eq!(on(&home), ["Plan 2-home", "Plan 6-here"]);
    });
}

/// A project an agent wants to delete. A workflow that is missed here loses its tasks, its plan or itself.
#[test]
fn every_unfinished_workflow_that_a_project_is_part_of_is_found() {
    let plan = |id: &str, project_id: &str| {
        let draft = json!({ "links": [], "tasks": [{
            "key": "one", "title": "One", "project_id": project_id, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        }] });
        format!(
            "INSERT INTO workflows (id, title, state, created_at, draft_json) VALUES ('{id}', 'Plan {id}', 'draft', '{id}', '{draft}')"
        )
    };
    let in_finished = "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id, workflow_project_id) \
         SELECT 'over', 'Over', 9, id, 9, 't', 't', 'finished', 'a' FROM swimlanes WHERE role = 'todo'";
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "b" }, { "id": "c", "hidden": true }],
        "rows": {
            "a": [
                workflow("running"),
                "INSERT INTO workflows (id, title, state, created_at) VALUES ('finished', 'Finished', 'done', 't')",
                plan("1-elsewhere", "a"),
                plan("2-from-another", "b"),
            ],
            "b": [member(TODO_B), in_finished, plan("3-own", "b"), plan("4-own-of-another", "a")],
            "c": [plan("5-from-hidden", "b")],
        },
    });
    with_world(world, |app| {
        let using = |project_id: &str| app.workflows.unfinished_workflows_using(project_id);
        assert_eq!(
            using("b").unwrap(),
            [
                "Plan 4-own-of-another",
                "Plan 3-own",
                "Workflow w",
                "Plan 2-from-another",
                "Plan 5-from-hidden",
            ]
        );
        assert!(
            using("c")
                .unwrap()
                .contains(&"Plan 5-from-hidden".to_owned())
        );

        // One project that cannot be read may hold another, so nobody hears that these are all.
        app.fake.set(&json!({ "closed": ["c"] }));
        let why = using("b").unwrap_err().to_string();
        assert_eq!(why, "The database connection is not open");
        app.fake.set(&json!({ "closed": [] }));
        execute(app, "c", "ALTER TABLE workflows RENAME TO elsewhere");
        let why = using("b").unwrap_err().to_string();
        assert!(why.contains("no such table: workflows"), "{why}");
        execute(app, "c", "ALTER TABLE elsewhere RENAME TO workflows");
        execute(app, "a", "ALTER TABLE workflows RENAME TO elsewhere");
        assert!(using("b").is_err());
        assert_eq!(reports(&events(app), "drafts_read"), 0);
    });
}

#[test]
fn boards_that_cannot_be_read_are_reported_and_their_tasks_shown_without_a_name() {
    let rows = [
        BUGS.to_owned(),
        workflow("running"),
        member("bugs-todo"),
        "ALTER TABLE boards RENAME TO elsewhere".to_owned(),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let view = app.workflows.read_workflow("a", WORKFLOW).unwrap();
        assert_eq!(view.tasks.len(), 1);
        assert_eq!(view.tasks[0].board_name, None);
        assert_eq!(reports(&events(app), "boards_read"), 1);
    });
}

#[test]
fn a_task_taken_in_from_a_board_that_is_gone_is_read_as_no_task_and_reports_nothing() {
    let rows = [
        task("two", 2, &todo_column()),
        "UPDATE tasks SET workflow_id = NULL, workflow_project_id = NULL".to_owned(),
    ];
    let world = json!({ "projects": [{ "id": "a" }, { "id": "b" }], "rows": { "b": rows } });
    with_world(world, |app| {
        let id = app
            .workflows
            .create_workflow("a", &WorkflowCreateInput::default())
            .unwrap()
            .id;
        let plan: PlanInput = serde_json::from_value(json!({
            "tasks": [{ "key": "taken", "title": "Taken", "existingTask": "2", "project": "Project b" }], "links": [],
        }))
        .unwrap();
        app.workflows.save_plan("a", &id, &plan).unwrap();
        events(app);
        app.fake.set(&json!({ "gone": ["b"] }));
        let error = app.workflows.tasks_a_start_resets("a", &id).unwrap_err();
        assert_eq!(error.to_string(), "That board is no longer in Kangentic.");
        assert_eq!(reports(&events(app), "take_in_read"), 0);
    });
}

#[test]
fn a_source_task_stays_when_its_board_has_no_done_column() {
    with_world(
        json!({ "projects": [{ "id": "a" }, { "id": "b" }] }),
        |app| {
            execute(
                app,
                "a",
                &format!(
                    "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at) \
                 VALUES ('source', 'Plan it', 1, {}, 0, 't', 't')",
                    todo_column()
                ),
            );
            let input = WorkflowCreateInput {
                title: Some("W".to_owned()),
                brief: None,
                source_task_id: Some("source".to_owned()),
            };
            let id = app.workflows.create_workflow("a", &input).unwrap().id;
            let plan: PlanInput = serde_json::from_value(json!({
                "tasks": [{ "key": "one", "title": "One", "project": "Project b" }], "links": [],
            }))
            .unwrap();
            app.workflows.save_plan("a", &id, &plan).unwrap();
            execute(app, "a", "DELETE FROM swimlanes WHERE role = 'done'");
            events(app);
            let started = app
                .run(app.workflows.start_workflow("a", &id, &[]))
                .unwrap();
            assert_eq!(started.superseded_source, None);
            assert_eq!(started.created_count, 1);
            let asked = events(app);
            assert!(asked.iter().all(|event| event[0] != "move"), "{asked:?}");
            assert_eq!(reports(&asked, "start_done_move"), 0);
        },
    );
}

fn link_from(project_id: &str, blocker: &str) -> String {
    format!(
        "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id, blocked_task_id, created_at) \
         VALUES ('l', '{WORKFLOW}', '{project_id}', '{blocker}', 'a', '{TASK}', 't')"
    )
}

#[test]
fn a_board_that_fails_otherwise_than_sqlite_ends_the_reading() {
    let world = json!({
        "projects": [{ "id": "a" }, { "id": "c", "at": "closed" }],
        "rows": { "a": [workflow("running"), member(TODO_A)] },
    });
    with_world(world, |app| {
        let not_open = "The database connection is not open";
        let error = app.workflows.read_workflow("a", WORKFLOW).unwrap_err();
        assert_eq!(error.to_string(), not_open);
        let error = app
            .workflows
            .read_workflow_detail("a", WORKFLOW)
            .unwrap_err();
        assert_eq!(error.to_string(), not_open);
    });
}

#[test]
fn a_task_that_is_done_has_no_column_left_to_wait_in() {
    let executing = "00000000-0000-4000-8000-000000000003";
    let gate = format!(
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, created_at, updated_at, final_line, text_match_source) \
         VALUES ('r', '{executing}', 'Ship', 'move_to_column', 'turn_end', 0, '{{\"targetColumn\":\"Next\"}}', 't', 't', 'Ship it', 'user')"
    );
    let rows = [
        workflow("running"),
        member(TODO_A),
        gate,
        format!("UPDATE swimlanes SET description = 'Ships it' WHERE id = '{executing}'"),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let gates = || {
            let view = app.workflows.read_workflow("a", WORKFLOW).unwrap();
            view.tasks[0]
                .default_route_gates
                .clone()
                .unwrap_or_default()
        };
        assert_eq!(gates().len(), 1);
        // Done moves before every column, so that all of them count as ahead of it.
        execute(
            app,
            "a",
            "UPDATE swimlanes SET position = -1 WHERE role = 'done'; \
             UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = 'done')",
        );
        assert!(gates().is_empty());
    });
}

#[test]
fn a_card_that_waits_is_added_to_a_task_of_the_plan_that_is_still_in_to_do() {
    let rows = [
        task("two", 2, &todo_column()),
        task("three", 3, &todo_column()),
        "UPDATE tasks SET workflow_id = NULL, workflow_project_id = NULL".to_owned(),
        // As a newer version of the app may write it.
        "UPDATE tasks SET plan_approval = 'by-a-quorum' WHERE id = 'three'".to_owned(),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let id = app
            .workflows
            .create_workflow("a", &WorkflowCreateInput::default())
            .unwrap()
            .id;
        let added = ViewTaskInput {
            title: Some("New".to_owned()),
            ..ViewTaskInput::default()
        };
        app.workflows.add_view_task("a", &id, added).unwrap();
        let view = app.workflows.read_workflow("a", &id).unwrap();
        assert_eq!(view.tasks.len(), 1);

        let plan: PlanInput = serde_json::from_value(
            json!({ "tasks": [{ "key": "taken", "title": "Taken", "existingTask": "2" }], "links": [] }),
        )
        .unwrap();
        app.workflows.save_plan("a", &id, &plan).unwrap();
        let card = TaskOnBoard {
            project_id: "a",
            task_id: "three",
        };
        app.workflows
            .add_card_blocker("a", &id, "taken", card)
            .unwrap();
        let draft = text_of(app, "SELECT draft_json FROM workflows").unwrap();
        // No row gives a value that this version does not know.
        assert!(!draft.contains("by-a-quorum"), "{draft}");
        assert_eq!(
            app.workflows.read_workflow("a", &id).unwrap().tasks.len(),
            2
        );
    });
}

#[test]
fn a_deleted_task_that_no_workflow_has_keeps_the_links_as_they_are() {
    let rows = [
        workflow("running"),
        task("two", 2, &todo_column()),
        link_from("a", "two"),
    ];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let mut task = app.task("a", "two");
        task.workflow_id = None;
        task.workflow_project_id = None;
        app.workflows.remove_home_links(&task).unwrap();
        assert_eq!(count_of(app, "SELECT COUNT(*) FROM task_links"), 1);
    });
}

#[test]
fn a_profile_is_not_found_on_a_project_that_has_no_folder_of_its_own() {
    let world = json!({
        "projects": [{ "id": "a", "path": "" }],
        "profiles": [{ "id": "p1", "name": "Fast", "columns": {} }],
    });
    with_world(world, |app| {
        let id = app
            .workflows
            .create_workflow("a", &WorkflowCreateInput::default())
            .unwrap()
            .id;
        let plan: PlanInput = serde_json::from_value(
            json!({ "tasks": [{ "key": "one", "title": "One", "profile": "Fast" }], "links": [] }),
        )
        .unwrap();
        let error = app.workflows.save_plan("a", &id, &plan).unwrap_err();
        let error = error.to_string();
        assert!(error.contains("Its profiles: (none defined)."), "{error}");
    });
}
