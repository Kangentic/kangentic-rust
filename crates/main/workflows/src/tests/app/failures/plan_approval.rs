//! What the code that reads plan approvals asks the workflows, through the two traits it asks them by.

use std::collections::HashSet;

use kangentic_agent_launch::plan_approval::{StoredApproval, WorkflowNotices, WorkflowStore};
use serde_json::json;

use super::{TASK, TODO_A, WORKFLOW, events, member, reports, text_of, workflow};
use crate::tests::app::with_world;
use crate::{WorkflowError, Workflows};

#[test]
fn the_plan_approval_code_gets_the_boards_answers_from_the_workflows() {
    let rows = [workflow("running"), member(TODO_A)];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let workflows = &*app.workflows;

        let memberships = WorkflowNotices::memberships(workflows, "a").unwrap();
        assert_eq!(memberships.len(), 1);
        assert_eq!(memberships[0].workflow_id, WORKFLOW);
        let home = json!(memberships[0].workflow_project_id);
        assert_eq!(home, json!("a"));
        assert_eq!(WorkflowNotices::project_ids(workflows).unwrap(), ["a"]);
        let open = WorkflowNotices::open_workflows(workflows, "a").unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, WORKFLOW);

        // A board that is gone has nothing.
        app.fake.set(&json!({ "gone": ["a"] }));
        assert!(
            WorkflowNotices::memberships(workflows, "a")
                .unwrap()
                .is_empty()
        );
        assert!(
            WorkflowNotices::open_workflows(workflows, "a")
                .unwrap()
                .is_empty()
        );
        app.fake.set(&json!({ "gone": [] }));

        // Without a window or a listener a change is told to nobody.
        app.workflows.set_changed_window(Some(app.window()));
        events(app);
        WorkflowNotices::notify_changed(workflows, "a", WORKFLOW);
        app.tick(1000.0);
        let asked = events(app);
        assert!(
            asked.iter().any(|event| event[1] == "workflow:changed"),
            "{asked:?}"
        );

        let refused = WorkflowError::Refused("no".to_owned());
        assert!(!<Workflows as WorkflowStore>::is_database_failure(&refused));
        let busy = WorkflowError::from(kangentic_db_repositories::RepositoryError::Sqlite(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                None,
            ),
        ));
        assert!(<Workflows as WorkflowStore>::is_database_failure(&busy));
        WorkflowStore::report_adoption(workflows, &refused);
        assert_eq!(reports(&events(app), "plan_approval_adopt"), 1);

        // A value of a newer version of the app is stored as it is.
        let newer: StoredApproval = serde_json::from_value(json!("by-a-quorum")).unwrap();
        WorkflowStore::set_task_plan_approval(workflows, "a", TASK, &newer).unwrap();
        let stored = text_of(app, "SELECT plan_approval FROM tasks");
        assert_eq!(stored.as_deref(), Some("by-a-quorum"));
    });
}

#[test]
fn the_plan_approval_code_is_told_which_columns_only_a_person_leaves() {
    let executing = "00000000-0000-4000-8000-000000000003";
    // A move on to the next column, on a line that only the user writes.
    let gate = format!(
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, created_at, updated_at, final_line, text_match_source) \
         VALUES ('r', '{executing}', 'Ship', 'move_to_column', 'turn_end', 0, '{{\"targetColumn\":\"Next\"}}', 't', 't', 'Ship it', 'user')"
    );
    let rows = [workflow("running"), member(TODO_A), gate];
    with_world(json!({ "rows": { "a": rows } }), |app| {
        let columns = app.columns("a");
        let task = app.task("a", TASK);
        let waits = app.workflows.board_waits("a", &columns, &task);
        assert_eq!(waits, HashSet::from([executing.to_owned()]));

        // A board that is gone has none, and one that cannot be asked for is reported.
        app.fake.set(&json!({ "gone": ["a"] }));
        assert!(app.workflows.board_waits("a", &columns, &task).is_empty());
        assert_eq!(reports(&events(app), "board_waits_read"), 0);
        app.fake.set(&json!({ "gone": [], "closed": ["a"] }));
        assert!(app.workflows.board_waits("a", &columns, &task).is_empty());
        assert_eq!(reports(&events(app), "board_waits_read"), 1);
    });
}
