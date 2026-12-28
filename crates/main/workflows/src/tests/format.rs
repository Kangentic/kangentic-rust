use kangentic_shared_types::{Number, WorkflowState};

use super::cases;
use crate::{
    WorkflowTaskView, WorkflowView, board_task_label, describe_plan_approval_for_reply,
    describe_routes_for_reply, describe_state, describe_waits_for_reply, format_workflow, list_of,
};

#[test]
fn a_workflow_reads_as_in_the_original() {
    for case in cases("format-workflow") {
        let view: WorkflowView = case.argument(0);
        let shown: Option<WorkflowState> = case.argument(1);
        case.assert_returns(&(
            format_workflow(&view, shown),
            describe_state(&view.workflow, shown),
            describe_plan_approval_for_reply(&view),
        ));
    }
}

#[test]
fn the_waits_read_as_in_the_original() {
    for case in cases("format-waits") {
        let tasks: Vec<WorkflowTaskView> = case.argument(0);
        let (is_draft, listed): (bool, Vec<String>) = (case.argument(1), case.argument(2));
        case.assert_returns(&(
            describe_waits_for_reply(&tasks, is_draft, &listed),
            describe_routes_for_reply(&tasks, is_draft, &listed),
        ));
    }
}

#[test]
fn lists_and_labels_read_as_in_the_original() {
    for case in cases("format-lists") {
        case.assert_returns(&list_of(&case.argument::<Vec<String>>(0)));
    }
    for case in cases("board-task-label") {
        let board: Option<String> = case.argument(0);
        case.assert_returns(&board_task_label(
            board.as_deref(),
            case.argument::<Number>(1),
        ));
    }
}
