//! What a move asks of the workflows when a task leaves Done reaches the app's own workflows.

use kangentic_agent_commands::app::WorkflowCalls;
use kangentic_shared_types::{OrUnknown, WorkflowState};
use kangentic_workflows::{PlanInput, PlannedTaskInput};

use super::workflow_app::Boards;
use crate::task_move::outside::MoveWorkflows;

fn one_task() -> PlanInput {
    let task = PlannedTaskInput {
        key: Some("one".to_owned()),
        title: Some("Add the button".to_owned()),
        ..PlannedTaskInput::default()
    };
    PlanInput {
        title: Some("Export".to_owned()),
        tasks: Some(vec![task]),
        links: Some(Vec::new()),
        revision: None,
    }
}

/// A task that leaves Done pauses its running workflow. A move that then fails leaves the workflow running again.
// runs-here: the workflows work on databases in memory, and everything around them is a stand-in.
#[test]
fn a_reopen_pauses_the_workflow_until_the_move_is_taken_back() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, async {
        let boards = Boards::new();
        let calls: &dyn WorkflowCalls = &*boards.workflows;
        let id = calls.create("a", None, &one_task()).unwrap().id;
        calls.start("a", &id, &[]).await.unwrap();
        let task = boards.task("a", "Add the button");
        // It has been done since before the reopen.
        boards.sql(
            "a",
            "UPDATE tasks SET archived_at = '2026-12-01T00:00:00.000Z'",
        );
        let workflows: &dyn MoveWorkflows = &*boards.workflows;

        let records = workflows.pause_for_reopen("a", &task).await.unwrap();
        assert_eq!(records.len(), 1);
        let paused = Some(OrUnknown::Known(WorkflowState::Paused));
        assert_eq!(workflows.state_of(&task, "a"), paused);

        workflows.undo_reopen("a", &records).await;
        let running = Some(OrUnknown::Known(WorkflowState::Running));
        assert_eq!(workflows.state_of(&task, "a"), running);
    });
}
