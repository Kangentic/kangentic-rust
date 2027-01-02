//! A board that a command names when the other projects, where its name is looked for too, cannot be read.

use serde_json::{Map, Value, json};

use super::world::steps_in;

const WORKFLOW: &str =
    "INSERT INTO workflows (id, title, state, created_at) VALUES ('w1', 'Ship', 'draft', 'w')";
const INVOICES: &str = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('inv', 'Invoices', 1, 0, 't')";

fn world(more: Value) -> Map<String, Value> {
    let mut world = json!({ "rows": { "a": [WORKFLOW], "b": [INVOICES] } });
    let world = world.as_object_mut().unwrap();
    world.extend(more.as_object().unwrap().clone());
    std::mem::take(world)
}

/// The answer of one command, and what it reported.
fn told(more: Value, command: &str, params: Value) -> (Value, Vec<String>) {
    let (answer, asked) = steps_in(world(more), &[(command, params)]).remove(0);
    let reported = asked.iter().filter(|event| event[0] == "reported");
    (answer, reported.map(ToString::to_string).collect())
}

fn listed(more: Value) -> (Value, Vec<String>) {
    told(more, "list_tasks", json!({ "board": "Invoices" }))
}

#[test]
fn a_board_of_a_project_that_nobody_opened_is_found_without_opening_it() {
    let (open, _) = listed(json!({}));
    let error = open["error"].as_str().unwrap();
    assert!(error.contains("no board named \"Invoices\""), "{error}");
    assert!(error.contains("Mobile"), "{error}");
    let (unopened, reported) = listed(json!({ "unopened": ["b"] }));
    assert_eq!(unopened, open);
    assert!(reported.is_empty(), "{reported:?}");
}

#[test]
fn a_project_whose_boards_cannot_be_read_is_reported_and_left_out() {
    let broken = json!({ "b": ["ALTER TABLE boards RENAME COLUMN name TO elsewhere"] });
    for more in [
        json!({ "rows": broken }),
        json!({ "rows": broken, "unopened": ["b"] }),
    ] {
        let (answer, reported) = listed(more);
        let error = answer["error"].as_str().unwrap();
        assert!(error.starts_with("No board named \"Invoices\"."), "{error}");
        assert_eq!(reported.len(), 1, "{reported:?}");
        assert!(reported[0].contains("list_boards"), "{reported:?}");
        assert!(reported[0].contains("no such column"), "{reported:?}");
    }
}

/// The two boards can have columns of the same names, and the caller would take them for what is left here.
#[test]
fn a_deleted_column_leaves_the_names_of_its_own_board_alone() {
    let second = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bug', 'Bugfix', 1, 0, 't'); \
        INSERT INTO swimlanes (id, board_id, name, position, created_at) VALUES ('bug-t', 'bug', 'Triage', 0, 't')";
    let params = json!({ "column": "Code Review", "board": "Default" });
    let (answer, _) = told(
        json!({ "rows": { "a": [second] } }),
        "delete_column",
        params,
    );
    let left = answer["data"]["remainingColumns"].as_array();
    let left = left.unwrap_or_else(|| panic!("{answer}"));
    assert!(left.contains(&json!("Planning")), "{left:?}");
    assert!(!left.contains(&json!("Triage")), "{left:?}");
}

/// A project of that name is there twice, so a name alone would reach the wrong one.
#[test]
fn a_move_to_a_board_of_a_project_whose_name_is_shared_names_its_id() {
    let made =
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
        SELECT 't1', 'One', 1, id, 0, 't', 't' FROM swimlanes WHERE role = 'todo'";
    for (name, call) in [
        (
            "Mobile",
            "targetProject: \"Mobile\" and board: \"Invoices\".",
        ),
        (
            "shop",
            "targetProject: \"b\" and board: \"Invoices\" (shop).",
        ),
    ] {
        let more = json!({ "otherName": name, "rows": { "a": [made], "b": [INVOICES] } });
        let task = json!({ "taskId": "t1", "board": "Invoices", "column": "Planning" });
        let (answer, _) = told(more, "move_task", task);
        let error = answer["error"].as_str().unwrap();
        assert!(error.ends_with(call), "{error}");
    }
}

#[test]
fn a_planned_task_is_not_made_when_the_projects_cannot_be_read() {
    let task = json!({ "workflow": "w1", "title": "One", "board": "Invoices" });
    let (answer, _) = told(json!({ "noProjects": true }), "add_workflow_task", task);
    // The words of the failure itself, with no task put before them as a refusal of the board has.
    let error = "The workflow could not be changed: The projects were not read.";
    assert_eq!(answer, json!({ "success": false, "error": error }));
}

#[test]
fn a_task_planned_in_a_project_without_a_database_names_no_board() {
    let made =
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
        SELECT 't1', 'One', 1, id, 0, 't', 't' FROM swimlanes WHERE role = 'todo'";
    let more = json!({ "flow": { "project": "gone" }, "rows": { "a": [WORKFLOW, made] } });
    let task =
        json!({ "workflow": "w1", "title": "One", "taskProject": "Gone", "board": "Invoices" });
    let (_, asked) = steps_in(world(more), &[("add_workflow_task", task)]).remove(0);
    let added = asked.iter().find(|event| event[0] == "add");
    let added = added.unwrap_or_else(|| panic!("{asked:?}")).to_string();
    assert!(added.contains("\"One\""), "{added}");
    assert!(!added.contains("Invoices"), "{added}");
}
