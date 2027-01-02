//! Where a "Move to" list can send a card: the columns of its own board, and those of the project's other boards
//! (`move-targets.ts` of 0.77.0).
//!
//! Two boards often have a column of the same name, so a list that mixed them would send a card to the wrong one.

use std::collections::HashMap;

use kangentic_i18n::t;
use kangentic_shared_domain::project_boards::board_name_or_first;
use kangentic_shared_types::{BoardName, ProjectBoardSummary, Swimlane, SwimlaneRole};

use crate::Shared;

/// Another board of the project, with the columns a card can go to there.
#[derive(Debug, Clone, PartialEq)]
pub struct OtherBoard {
    pub board_id: String,
    pub board_name: String,
    pub lanes: Vec<Shared<Swimlane>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MoveTargets {
    pub own: Vec<Shared<Swimlane>>,
    /// In the order of the project's boards. A board with no column to offer is not among them.
    pub others: Vec<OtherBoard>,
}

impl MoveTargets {
    /// How many rows the list begins with, before another board is opened.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.own.len() + self.others.len()
    }

    /// Every column a card can go to, on whatever board.
    pub fn lanes(&self) -> impl Iterator<Item = &Shared<Swimlane>> {
        let others = self.others.iter().flat_map(|board| &board.lanes);
        self.own.iter().chain(others)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.row_count() == 0
    }
}

/// Whether a list or a shortcut can send a task to this column: not Done, and none that is hidden. Done is stored as
/// hidden too, but nothing in the database holds the two together.
#[must_use]
pub fn is_move_destination(lane: &Swimlane) -> bool {
    lane.role != Some(SwimlaneRole::Done.into()) && !lane.is_archived && !lane.is_ghost
}

/// The names of a project's boards. `None` is before they are read.
#[must_use]
pub fn move_boards_of(boards: Option<&[ProjectBoardSummary]>) -> Vec<BoardName> {
    let named = boards.into_iter().flatten().map(|board| BoardName {
        id: board.id.clone(),
        name: board.name.clone(),
    });
    named.collect()
}

fn name_of<'a>(boards: &'a [BoardName], board_id: &str) -> &'a str {
    let board = boards.iter().find(|board| board.id == board_id);
    board_name_or_first(board.and_then(|board| board.name.as_deref()))
}

/// Parts the project's columns into the board a task moves from and the others. Without that board they are one list,
/// as in a project with one board.
#[must_use]
pub fn move_targets_of(
    lanes: &[Shared<Swimlane>],
    boards: &[BoardName],
    board_id: Option<&str>,
    accepts: impl Fn(&Swimlane) -> bool,
) -> MoveTargets {
    let mut targets = MoveTargets::default();
    let mut places: HashMap<&str, usize> = HashMap::new();
    for lane in lanes.iter().filter(|lane| accepts(lane)) {
        if board_id.is_none_or(|board_id| lane.board_id == board_id) {
            targets.own.push(lane.clone());
            continue;
        }
        let place = *places.entry(&lane.board_id).or_insert_with(|| {
            targets.others.push(OtherBoard {
                board_id: lane.board_id.clone(),
                board_name: name_of(boards, &lane.board_id).to_owned(),
                lanes: Vec::new(),
            });
            targets.others.len() - 1
        });
        targets.others[place].lanes.push(lane.clone());
    }
    targets.others.sort_by_key(|other| {
        let place = boards.iter().position(|board| board.id == other.board_id);
        place.unwrap_or(boards.len())
    });
    targets
}

/// The board a column is on, or `None` for a column nobody knows.
#[must_use]
pub fn board_id_of_lane<'a>(lanes: &'a [Shared<Swimlane>], lane_id: &str) -> Option<&'a str> {
    let lane = lanes.iter().find(|lane| lane.id == lane_id)?;
    Some(&lane.board_id)
}

/// What a toast says of a card that went to another board. It names that board too, because a column's name alone may be
/// one of the board in view. `None` for a move inside one board, for which the caller has a text of its own.
#[must_use]
pub fn moved_to_board_message(
    task_title: &str,
    from_lane_id: &str,
    to_lane_id: &str,
    lanes: &[Shared<Swimlane>],
    boards: &[BoardName],
) -> Option<String> {
    let from = board_id_of_lane(lanes, from_lane_id);
    arrived_on_board_message(&[task_title], from, to_lane_id, lanes, boards)
}

/// The same for tasks out of the backlog, while `from_board_id` was the board in view.
#[must_use]
pub fn arrived_on_board_message(
    task_titles: &[&str],
    from_board_id: Option<&str>,
    to_lane_id: &str,
    lanes: &[Shared<Swimlane>],
    boards: &[BoardName],
) -> Option<String> {
    let target = lanes.iter().find(|lane| lane.id == to_lane_id)?;
    if from_board_id? == target.board_id {
        return None;
    }
    let (column_name, board_name) = (target.name.as_str(), name_of(boards, &target.board_id));
    match task_titles {
        [] => None,
        [task_title] => Some(t!(
            "\"{taskTitle}\" is now in {columnName} on {boardName}.",
            taskTitle = *task_title,
            columnName = column_name,
            boardName = board_name
        )),
        several => Some(t!(
            "{taskCount, plural, one {# task is now in {columnName} on {boardName}.} other {# tasks are now in {columnName} on {boardName}.}}",
            taskCount = several.len(),
            columnName = column_name,
            boardName = board_name
        )),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn lane(id: &str, board_id: &str, name: &str) -> Shared<Swimlane> {
        let lane = json!({
            "id": id, "board_id": board_id, "name": name, "description": null, "role": null,
            "position": 0, "color": "#fff", "icon": null, "is_archived": false, "is_ghost": false,
            "permission_mode": null, "auto_spawn": true, "auto_command": null, "auto_command_mode": "immediate",
            "first_message_enabled": true, "first_message": null, "first_message_filter": null,
            "first_message_condition": null, "plan_exit_target_id": null, "plan_approval": "manual",
            "agent_override": null, "model_override": null, "effort_override": null, "handoff_context": false,
            "session_target": "main", "session_spawn_strategy": "resume", "max_agents": null, "created_at": "",
        });
        Shared::new(serde_json::from_value(lane).unwrap())
    }

    fn lanes() -> [Shared<Swimlane>; 5] {
        [
            lane("home-todo", "home", "To Do"),
            lane("home-build", "home", "Build"),
            lane("bugs-todo", "bugs", "To Do"),
            lane("bugs-fix", "bugs", "Fix"),
            lane("docs-todo", "docs", "To Do"),
        ]
    }

    fn boards() -> [BoardName; 3] {
        [("docs", "Docs"), ("home", "Features"), ("bugs", "Bugfix")].map(|(id, name)| BoardName {
            id: id.to_owned(),
            name: Some(name.to_owned()),
        })
    }

    fn shape(targets: &MoveTargets) -> serde_json::Value {
        let ids = |lanes: &[Shared<Swimlane>]| -> Vec<String> {
            lanes.iter().map(|lane| lane.id.clone()).collect()
        };
        let others = targets.others.iter();
        let others: Vec<_> = others
            .map(|board| json!([board.board_name, ids(&board.lanes)]))
            .collect();
        json!([ids(&targets.own), others])
    }

    #[test]
    fn the_own_board_comes_first_and_then_each_other_one_in_the_projects_order() {
        let targets = move_targets_of(&lanes(), &boards(), Some("home"), |lane| {
            lane.id != "home-todo"
        });
        let others = json!([
            ["Docs", ["docs-todo"]],
            ["Bugfix", ["bugs-todo", "bugs-fix"]]
        ]);
        assert_eq!(shape(&targets), json!([["home-build"], others]));
    }

    #[test]
    fn a_board_with_no_column_to_offer_is_left_out() {
        let targets = move_targets_of(&lanes(), &boards(), Some("home"), |lane| {
            lane.board_id != "docs"
        });
        let names: Vec<_> = targets
            .others
            .iter()
            .map(|board| &board.board_name)
            .collect();
        assert_eq!(names, ["Bugfix"]);
    }

    #[test]
    fn a_project_with_one_board_has_no_others_even_before_its_boards_are_read() {
        let lanes = &lanes()[..2];
        let targets = move_targets_of(lanes, &[], Some("home"), |_| true);
        assert_eq!(shape(&targets), json!([["home-todo", "home-build"], []]));
        assert!(!targets.is_empty());
        assert!(move_targets_of(lanes, &[], Some("home"), |_| false).is_empty());
    }

    #[test]
    fn boards_nobody_has_read_stand_last_and_have_the_first_ones_name() {
        let targets = move_targets_of(&lanes(), &boards()[1..], Some("home"), |_| true);
        let names: Vec<_> = targets
            .others
            .iter()
            .map(|board| &board.board_name)
            .collect();
        assert_eq!(names, ["Bugfix", "Default"]);
    }

    #[test]
    fn it_is_one_list_when_the_board_is_not_known() {
        let lanes = lanes();
        let board = board_id_of_lane(&lanes, "gone");
        assert_eq!(
            move_targets_of(&lanes, &boards(), board, |_| true)
                .own
                .len(),
            5
        );
    }

    #[test]
    fn no_list_and_no_shortcut_leads_to_done_or_to_a_hidden_column() {
        let changed = |change: fn(&mut Swimlane)| lane("a", "home", "A").with(change);
        assert!(is_move_destination(&changed(|_| ())));
        let hidden: [fn(&mut Swimlane); 3] = [
            |lane| lane.role = Some(SwimlaneRole::Done.into()),
            |lane| lane.is_archived = true,
            |lane| lane.is_ghost = true,
        ];
        for hide in hidden {
            assert!(!is_move_destination(&changed(hide)));
        }
    }

    #[test]
    fn a_move_to_another_board_names_the_column_and_the_board() {
        let moved = |to| moved_to_board_message("Fix totals", "home-todo", to, &lanes(), &boards());
        let said = "\"Fix totals\" is now in To Do on Bugfix.";
        assert_eq!(moved("bugs-todo").as_deref(), Some(said));
        // The caller has a text of its own for these.
        assert_eq!(moved("home-build"), None);
        assert_eq!(moved("gone"), None);
    }

    #[test]
    fn several_tasks_are_counted_and_one_is_named() {
        let arrived = |titles: &[&str], to| {
            arrived_on_board_message(titles, Some("home"), to, &lanes(), &boards())
        };
        let two = arrived(&["Fix totals", "Fix tax"], "bugs-fix");
        assert_eq!(two.as_deref(), Some("2 tasks are now in Fix on Bugfix."));
        let one = arrived(&["Fix totals"], "bugs-fix");
        assert_eq!(
            one.as_deref(),
            Some("\"Fix totals\" is now in Fix on Bugfix.")
        );
        assert_eq!(arrived(&["Fix totals"], "home-build"), None);
        assert_eq!(arrived(&[], "bugs-fix"), None);
    }
}
