use indexmap::IndexMap;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{Number, SwimlaneRole, Task, WorkflowSummary};
use kangentic_ui_utils_board::board_task_filter::*;
use kangentic_ui_utils_board::board_task_index::BoardTaskIndex;
use kangentic_ui_utils_board::board_workflow::*;
use serde_json::{Value, json};

use crate::{cases, check};

#[test]
fn search_and_filter() {
    check("board-task-filter", |case| {
        let record: Value = case.argument(0);
        let labels: Vec<String> = serde_json::from_value(record["labels"].clone()).unwrap();
        let task = FilterableTask {
            priority: Number::new(record["priority"].as_f64().unwrap()),
            labels: &labels,
            title: record["title"].as_str().unwrap(),
            description: record["description"].as_str().unwrap(),
            display_id: record["display_id"].as_f64().map(Number::new),
        };
        let filter = board_task_filter(
            &case.argument::<String>(1),
            case.argument(2),
            case.argument::<Vec<String>>(3).into_iter().collect(),
        );
        json!({
            "search": filter.normalized_search,
            "digits": filter.ticket_digits,
            "open": is_open_filter(&filter),
            "matches": matches_board_task_filter(&task, &filter),
        })
    });
}

#[test]
fn a_task_by_its_id() {
    let card: Task = cases("board-workflow-of")[0].argument(0);
    check("find-board-task", |case| {
        let ids: Vec<String> = case.argument(0);
        let tasks = ids.into_iter().enumerate().map(|(index, id)| Task {
            id,
            title: format!("task {index}"),
            ..card.clone()
        });
        let tasks: Vec<Task> = tasks.collect();
        let index = BoardTaskIndex::new(&tasks);
        let found = index.find(&tasks, &case.argument::<String>(1));
        found.map(|task| task.title.clone())
    });
}

#[test]
fn the_workflow_of_a_card() {
    let summaries = &cases("board-workflow-summaries")[0];
    let here: Vec<WorkflowSummary> = summaries.argument(0);
    let elsewhere: IndexMap<String, Vec<WorkflowSummary>> = summaries.argument(1);
    check("board-workflow-of", |case| {
        let board: Option<String> = case.argument(1);
        board_workflow_of(&here, &elsewhere, &case.argument(0), board.as_deref())
    });
}

fn flow(case: &Case, place: usize) -> Option<BoardWorkflow> {
    let flow: Value = case.argument(place);
    let text = |name: &str| flow[name].as_str().unwrap().to_owned();
    (!flow.is_null()).then(|| BoardWorkflow {
        workflow_id: text("workflowId"),
        home_project_id: text("homeProjectId"),
        title: text("title"),
        color_slot: serde_json::from_value(flow["colorSlot"].clone()).unwrap(),
        state: serde_json::from_value(flow["state"].clone()).unwrap(),
        waiting_for: serde_json::from_value(flow["waitingFor"].clone()).unwrap(),
        has_links: false,
        stall_reason: None,
    })
}

#[test]
fn what_the_lock_allows() {
    let card: Task = cases("board-workflow-of")[0].argument(0);
    let card = Task {
        display_id: Number::from(12),
        ..card
    };
    check("board-move-refusal", |case| {
        let workflow = flow(case, 0);
        let target: Value = case.argument(1);
        let target = target["id"].as_str().map(|id| MoveTarget {
            id,
            role: serde_json::from_value(target["role"].clone()).unwrap(),
        });
        let (stopped, from_role): (bool, Option<SwimlaneRole>) =
            (case.argument(2), case.argument(3));
        json!({
            "refusal": board_move_refusal(workflow.as_ref(), &card, target, stopped, from_role),
            "locked": workflow.as_ref().map(|workflow| is_locked_on_board(workflow, stopped, from_role)),
            "sendAway": send_away_refusal(workflow.as_ref(), card.display_id, stopped),
        })
    });
    check("workflow-refusal-texts", |case| {
        let message: String = case.argument(0);
        (
            is_workflow_lock_message(&message, card.display_id, flow(case, 1).as_ref()),
            translated_workflow_refusal(&message, card.display_id),
        )
    });
    check("board-waiting", |case| {
        board_waiting(flow(case, 0).as_ref())
    });
}
