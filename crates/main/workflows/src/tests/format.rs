use kangentic_shared_types::{Number, WorkflowState, WorkflowTaskPlace};

use super::cases;
use crate::{
    WorkflowTaskView, WorkflowView, describe_plan_approval_for_reply, describe_routes_for_reply,
    describe_state, describe_waits_for_reply, format_workflow, list_of, project_task_label,
};

#[test]
fn a_workflow_reads_as_in_the_original() {
    for case in cases("newer/format-workflow") {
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
    for case in cases("newer/format-waits") {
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
        case.assert_returns(&project_task_label(
            board.as_deref(),
            case.argument::<Number>(1),
        ));
    }
}

/// A task that was taken in can reach Done before Start. Named as waiting, it sends the user to a card that has nothing to
/// approve.
#[test]
fn a_task_in_done_is_counted_and_never_named_as_waiting() {
    let views = cases("newer/format-workflow").into_iter();
    let mut view = views
        .map(|case| case.argument::<WorkflowView>(0))
        .find(|view| describe_plan_approval_for_reply(view).contains("Waits for you"))
        .unwrap();
    let waiting = view.tasks.iter().find(|task| {
        let task = WorkflowView {
            tasks: vec![(*task).clone()],
            ..view.clone()
        };
        describe_plan_approval_for_reply(&task).contains("Waits for you")
    });
    let mut working = waiting.unwrap().clone();
    working.other_project = None;
    working.display_id = Some(Number::from(41_usize));
    working.place = WorkflowTaskPlace::Todo;
    working.board_wait = working.route.clone();
    let mut done = working.clone();
    done.display_id = Some(Number::from(42_usize));
    done.place = WorkflowTaskPlace::Done;
    view.workflow.state = WorkflowState::Running.into();
    view.tasks = vec![working, done];

    let approval = describe_plan_approval_for_reply(&view);
    assert!(approval.contains(" 2 tasks Manual"), "{approval}");
    for clause in [approval, describe_waits_for_reply(&view.tasks, false, &[])] {
        assert!(clause.contains("#41 "), "{clause}");
        assert!(!clause.contains("#42"), "{clause}");
    }
}
