//! Which terminal is next, and which one is before.

use kangentic_shared_types::{Project, ProjectGroup, Session};
use kangentic_ui_hooks::input::cycle_targets::*;
use serde_json::{Value, json};

use crate::check;

fn direction(value: &Value) -> CycleDirection {
    if value.as_i64() == Some(1) {
        CycleDirection::Forward
    } else {
        CycleDirection::Back
    }
}

/// The original answers -1 for no place.
fn place(index: Option<usize>) -> Value {
    index.map_or(json!(-1), |index| json!(index))
}

fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn stepping_through_terminals() {
    check("cycle-index", |case| {
        let current: i64 = case.argument(1);
        place(cycle_index(
            case.argument(0),
            usize::try_from(current).ok(),
            direction(&case.argument(2)),
        ))
    });
    // The sidebar lists the projects without a group first since. Its own crate has that order.
    for recording in ["project-cycle-order", "newer/project-cycle-order"] {
        check(recording, |case| {
            let projects: Vec<Project> = case.argument(0);
            let groups: Vec<ProjectGroup> = case.argument(1);
            // Another task ports the sidebar's order, so the recording brings the original's.
            project_cycle_order(&projects, &groups, |asked_projects, asked_groups| {
                assert_eq!((asked_projects, asked_groups), (&projects[..], &groups[..]));
                case.argument(2)
            })
        });
    }
    check("terminal-cycle-list", |case| {
        let input: Value = case.argument(0);
        build_terminal_cycle_list(&TerminalCycleListInput {
            project_ids: &read::<Vec<String>>(&input["projectIds"]),
            sessions: &read::<Vec<Session>>(&input["sessions"]),
            remote_detail_task_ids: &read::<Vec<String>>(&input["remoteDetailTaskIds"]),
            command_terminals_elsewhere: &read(&input["commandTerminalsElsewhere"]),
        })
    });
    check("cycle-step", |case| {
        let input: Value = case.argument(0);
        let agent = |target: &Value| CycleTarget::Agent {
            project_id: read(&target["projectId"]),
            session_id: read(&target["sessionId"]),
            task_id: read(&target["taskId"]),
        };
        let list: Vec<CycleTarget> = input["list"]
            .as_array()
            .unwrap()
            .iter()
            .map(agent)
            .collect();
        place(cycle_step(&CycleStepInput {
            list: &list,
            current_session_id: text(&input["currentSessionId"]),
            current_project_id: text(&input["currentProjectId"]),
            project_ids: &read::<Vec<String>>(&input["projectIds"]),
            direction: direction(&input["direction"]),
        }))
    });
}
