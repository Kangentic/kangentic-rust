//! What the messages hand on to the real workflows, over two boards in memory: `a` and `b`. No agent runs.

use futures_util::FutureExt as _;
use kangentic_shared_types::{Number, WorkflowReopenedTask, WorkflowSupersession};
use kangentic_workflows::{ReleasedWorkflowTask, ReopenRecord, ViewTaskInput};

use super::workflow_app::Boards;
use crate::task_parts::TaskWorkflows;
use crate::workflows::{WorkflowPlace, WorkflowRequests};

/// A task on a board, in the column with this name.
fn insert_task(boards: &Boards, project_id: &str, task_id: &str, column: &str, archived_at: &str) {
    let column = boards.column_id(project_id, column);
    boards.sql(
        project_id,
        &format!(
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, archived_at)
             VALUES ('{task_id}', '{task_id}', '{column}', 0, 't', 't', 7, {archived_at})"
        ),
    );
}

#[test]
fn the_tasks_a_workflow_took_over_are_listed_for_the_board_that_was_asked_about() {
    let boards = Boards::new();
    insert_task(&boards, "a", "t-1", "Done", "'2'");
    let done = boards.column_id("a", "Done");
    boards.sql(
        "a",
        &format!(
            "INSERT INTO workflows (id, title, source_task_id, state, color_slot, created_at, started_at)
             VALUES ('w-1', 'Split', 't-1', 'running', 3, '1', '1');
             INSERT INTO task_moves (id, task_id, to_swimlane_id, origin, reason, at)
             VALUES ('m-1', 't-1', '{done}', 'workflow', 'Superseded by w-1', '2')"
        ),
    );

    let listed = WorkflowRequests::list_supersessions(&boards.workflows, "a").unwrap();

    assert_eq!(
        listed,
        [WorkflowSupersession {
            source_task_id: "t-1".to_owned(),
            workflow_id: "w-1".to_owned(),
            title: "Split".to_owned(),
            color_slot: Number::new(3.0),
        }]
    );
    let other = WorkflowRequests::list_supersessions(&boards.workflows, "b").unwrap();
    assert_eq!(other, []);
}

/// The columns a task waits in are its own setting. Its route stays as it was.
#[test]
fn the_column_a_task_is_to_wait_in_is_kept_for_that_task() {
    let boards = Boards::new();
    let workflows = &boards.workflows;
    let workflow = WorkflowRequests::create(workflows, "a", None).unwrap();
    let place = WorkflowPlace {
        project_id: "a",
        workflow_id: &workflow.id,
    };
    let input = ViewTaskInput {
        title: Some("Write it".to_owned()),
        ..ViewTaskInput::default()
    };
    let key = WorkflowRequests::add_task(workflows, place, input).unwrap();
    let executing = boards.column_id("a", "Executing");

    let waits = [executing.clone()];
    WorkflowRequests::set_wait(workflows, place, &key, Some(&waits)).unwrap();

    let detail = WorkflowRequests::detail(workflows, place).unwrap();
    let planned = detail.tasks[0].planned.as_ref().unwrap();
    assert_eq!(planned.wait_swimlane_ids, [executing]);

    let refused = WorkflowRequests::set_wait(workflows, place, &key, None).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "The columns to wait in must be a list of column ids."
    );
}

#[test]
fn deleting_the_tasks_that_never_started_counts_those_that_are_gone() {
    let boards = Boards::new();
    insert_task(&boards, "a", "t-1", "To Do", "NULL");
    let released = |task_id: &str, never_started| ReleasedWorkflowTask {
        project_id: "a".to_owned(),
        task_id: task_id.to_owned(),
        display_id: Number::new(7.0),
        other_project: None,
        never_started,
    };
    let tasks = vec![released("t-1", true), released("t-2", false)];

    let ended = WorkflowRequests::delete_never_started(&boards.workflows, tasks).now_or_never();

    assert_eq!(ended, Some((1, Vec::new())));
}

/// A move out of Done that did not happen leaves no workflow waiting for that task. The task's own board is the
/// one that was moved on, which need not be the workflow's.
#[test]
fn a_reopen_that_is_taken_back_leaves_the_workflow_waiting_for_the_other_tasks_only() {
    let boards = Boards::new();
    insert_task(&boards, "b", "t-1", "Done", "'1'");
    boards.sql(
        "a",
        r#"INSERT INTO workflows (id, title, state, created_at, started_at, paused_at, reopened_tasks)
           VALUES ('w-1', 'Split', 'paused', '1', '1', '5',
             '[{"taskId":"t-1","reopenedAt":"5"},{"taskId":"t-2","reopenedAt":"5"}]')"#,
    );
    let entry = |task_id: &str| WorkflowReopenedTask {
        task_id: task_id.to_owned(),
        reopened_at: "5".to_owned(),
    };
    let records = [ReopenRecord {
        home_project_id: "a".to_owned(),
        workflow_id: "w-1".to_owned(),
        entries: vec![entry("t-1")],
    }];

    let undone = TaskWorkflows::undo_reopen(&*boards.workflows, "b", &records).now_or_never();

    assert_eq!(undone, Some(()));
    let place = WorkflowPlace {
        project_id: "a",
        workflow_id: "w-1",
    };
    let detail = WorkflowRequests::detail(&boards.workflows, place).unwrap();
    assert_eq!(detail.workflow.reopened_tasks, Some(vec![entry("t-2")]));
}
