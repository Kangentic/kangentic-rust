//! The small functions, and the names of the agents.

use kangentic_port_fixtures::load;
use kangentic_shared_types::{Swimlane, Task, TaskReportAgentKind};
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::completed::agent_kind_labels::agent_kind_label;
use kangentic_ui_task_detail::{adjacent_swimlane, task_has_description_content};

#[test]
fn a_key_moves_a_task_to_the_column_the_original_picks() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "adjacent-swimlane") {
        let lanes: Vec<Swimlane> = case.argument(0);
        let lanes: Vec<_> = lanes.into_iter().map(Shared::new).collect();
        let current: String = case.argument(1);
        let next = adjacent_swimlane(&lanes, &current, case.argument(2));
        case.assert_returns(&next.map(|lane| &lane.id));
    }
}

/// Two boards count their places from nought each.
#[test]
fn a_key_moves_a_task_to_no_column_of_another_board() {
    let recorded = |name| load(env!("CARGO_MANIFEST_DIR"), name);
    let lanes: Vec<Swimlane> =
        serde_json::from_value(recorded("newer/two-boards")[0].returned().unwrap()).unwrap();
    let lanes: Vec<_> = lanes.into_iter().map(Shared::new).collect();
    for case in recorded("newer/adjacent-swimlane") {
        let from: String = case.argument(0);
        let next = adjacent_swimlane(&lanes, &from, case.argument(1));
        case.assert_returns(&next.map(|lane| &lane.id));
    }
}

#[test]
fn a_task_has_a_description_strip_when_the_original_shows_one() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "description-content") {
        let task: Task = case.argument(0);
        case.assert_returns(&task_has_description_content(&task, case.argument(1)));
    }
}

#[test]
fn each_agent_has_its_name() {
    let kinds = [
        TaskReportAgentKind::Main,
        TaskReportAgentKind::Isolated,
        TaskReportAgentKind::Design,
    ];
    assert_eq!(
        kinds.map(|kind| agent_kind_label(kind).show()),
        ["Main", "Isolated", "Design"]
    );
}
