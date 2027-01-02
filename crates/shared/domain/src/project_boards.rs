//! The names of a project's boards, and the columns of one of them (`project-boards.ts` and `columns-on-board.ts` in
//! `shared/board/` of 0.77.0).

use std::borrow::Cow;

use kangentic_i18n::{Text, text};
use kangentic_shared_types::{
    ProjectBoard, ProjectBoardDeleteBlock, ProjectBoardSummary, Swimlane,
};

use crate::js::trim;

/// What the home board is called once a project has a second one and nobody named it. It is stored in the database
/// and in `kangentic.json`, so it is the same word in every language of the app, like the name of a new column.
pub const FIRST_BOARD_NAME: &str = "Default";

/// A board with its id and the name somebody gave it, in the form of the database or of the page.
pub trait NamedBoard {
    fn id(&self) -> &str;
    fn given_name(&self) -> Option<&str>;
}

impl NamedBoard for ProjectBoard {
    fn id(&self) -> &str {
        &self.id
    }

    fn given_name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

impl NamedBoard for ProjectBoardSummary {
    fn id(&self) -> &str {
        &self.id
    }

    fn given_name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// A board's name, or the one it takes when the project gets a second board.
#[must_use]
pub fn board_name_of(board: &impl NamedBoard) -> &str {
    board_name_or_first(board.given_name())
}

/// [`board_name_of`] for where only the name of a board is known.
#[must_use]
pub fn board_name_or_first(name: Option<&str>) -> &str {
    name.unwrap_or(FIRST_BOARD_NAME)
}

/// Whether two names mean the same board. Capitals and the spaces around a name do not tell boards apart.
#[must_use]
pub fn is_same_board_name(left: &str, right: &str) -> bool {
    trim(left).to_lowercase() == trim(right).to_lowercase()
}

/// The board that already has this name. `except` is the one that is being renamed, which may keep its own.
#[must_use]
pub fn board_with_name<'a, Board: NamedBoard>(
    boards: &'a [Board],
    name: &str,
    except: Option<&str>,
) -> Option<&'a Board> {
    boards
        .iter()
        .find(|board| Some(board.id()) != except && is_same_board_name(board_name_of(*board), name))
}

/// What the dialog shows, and what an agent is refused with, for a name another board has.
#[must_use]
pub fn board_name_taken_message(name: &str) -> Text {
    text!("A board named \"{name}\" already exists.", name = name)
}

/// Said after the reason when a delete of a board stopped part way.
#[must_use]
pub fn tasks_already_deleted_message(count: usize) -> Text {
    text!(
        "{count, plural, one {# task was already deleted.} other {# tasks were already deleted.}}",
        count = count
    )
}

/// Why a board was not deleted, and what has to change first.
#[must_use]
pub fn board_delete_block_message(block: &ProjectBoardDeleteBlock) -> Text {
    match block {
        ProjectBoardDeleteBlock::LastBoard => text!("A project keeps at least one board."),
        ProjectBoardDeleteBlock::Agents { tasks } => {
            let names: Vec<String> = tasks
                .iter()
                .map(|task| format!("#{}", task.display_id))
                .collect();
            text!(
                "{count, plural, one {An agent is working on} other {Agents are working on}} {tasks}.",
                count = tasks.len(),
                tasks = names.join(", "),
            )
        }
        ProjectBoardDeleteBlock::Workflows { titles } => {
            let quoted: Vec<String> = titles.iter().map(|title| format!("\"{title}\"")).collect();
            text!(
                "{count, plural, one {An unfinished workflow has} other {Unfinished workflows have}} tasks on this board: {titles}.",
                count = titles.len(),
                titles = quoted.join(", "),
            )
        }
        ProjectBoardDeleteBlock::TaskFailed { display_id, reason } => text!(
            "Task #{displayId} could not be deleted. {reason}",
            displayId = display_id.to_string(),
            reason = reason,
        ),
        ProjectBoardDeleteBlock::TasksAdded => {
            text!("A task was added to this board while it was being deleted.")
        }
    }
}

/// The columns of the board that this column is on. A search by role, by name or by order means these, because another
/// board has a To Do too, and maybe a column of the same name. A column that is not among them gives them all.
pub fn columns_on_same_board<'a, I>(columns: I, column_id: Option<&str>) -> Vec<&'a Swimlane>
where
    I: IntoIterator<Item = &'a Swimlane>,
    I::IntoIter: Clone,
{
    let columns = columns.into_iter();
    let known = columns
        .clone()
        .find(|column| Some(column.id.as_str()) == column_id);
    let is_on_it = |column: &&Swimlane| known.is_none_or(|known| column.board_id == known.board_id);
    columns.filter(is_on_it).collect()
}

/// [`columns_on_same_board`] as a slice, which the helpers of a route take. The database gives its columns board by
/// board, and then nothing is copied.
#[must_use]
pub fn board_of_column<'a>(
    columns: &'a [Swimlane],
    column_id: Option<&str>,
) -> Cow<'a, [Swimlane]> {
    let known = columns
        .iter()
        .find(|column| Some(column.id.as_str()) == column_id);
    let Some(known) = known else {
        return Cow::Borrowed(columns);
    };
    let is_on_it = |column: &Swimlane| column.board_id == known.board_id;
    let mut runs = columns
        .chunk_by(|left, right| left.board_id == right.board_id)
        .filter(|run| run.first().is_some_and(is_on_it));
    match (runs.next(), runs.next()) {
        (Some(only), None) => Cow::Borrowed(only),
        _ => columns
            .iter()
            .filter(|column| is_on_it(column))
            .cloned()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn lane(id: &str, board_id: &str) -> Swimlane {
        serde_json::from_value(json!({
            "id": id, "board_id": board_id, "name": "A column", "description": null, "role": null,
            "position": 0, "color": "#fff", "icon": null, "is_archived": false, "is_ghost": false,
            "permission_mode": null, "auto_spawn": true, "auto_command": null, "auto_command_mode": "immediate",
            "first_message_enabled": true, "first_message": null, "first_message_filter": null,
            "first_message_condition": null, "plan_exit_target_id": null, "plan_approval": "ask",
            "agent_override": null, "model_override": null, "effort_override": null, "handoff_context": false,
            "session_target": "main", "session_spawn_strategy": "resume", "max_agents": null, "created_at": "",
        }))
        .unwrap()
    }

    #[test]
    fn a_column_is_looked_up_on_its_own_board() {
        let columns = [
            lane("todo", "home"),
            lane("bugs-todo", "bugs"),
            lane("done", "home"),
        ];
        let on_board = |id: Option<&str>| {
            let columns = columns_on_same_board(&columns, id);
            columns.iter().map(|column| &*column.id).collect::<Vec<_>>()
        };
        assert_eq!(on_board(Some("done")), ["todo", "done"]);
        assert_eq!(on_board(Some("bugs-todo")), ["bugs-todo"]);
        for unknown in [Some("gone"), None] {
            assert_eq!(on_board(unknown), ["todo", "bugs-todo", "done"]);
        }
    }

    #[test]
    fn the_columns_of_one_board_are_copied_only_out_of_a_mixed_list() {
        let mixed = [
            lane("todo", "home"),
            lane("bugs-todo", "bugs"),
            lane("done", "home"),
        ];
        let sorted = [
            lane("bugs-todo", "bugs"),
            lane("todo", "home"),
            lane("done", "home"),
        ];
        let look = |columns: &[Swimlane], id: Option<&str>| {
            let columns = board_of_column(columns, id);
            let is_copy = matches!(columns, Cow::Owned(_));
            let ids: Vec<String> = columns.iter().map(|column| column.id.clone()).collect();
            (ids.join(" "), is_copy)
        };
        assert_eq!(look(&sorted, Some("done")), ("todo done".to_owned(), false));
        assert_eq!(
            look(&sorted, Some("bugs-todo")),
            ("bugs-todo".to_owned(), false)
        );
        assert_eq!(look(&mixed, Some("todo")), ("todo done".to_owned(), true));
        for unknown in [Some("gone"), None] {
            let all = ("todo bugs-todo done".to_owned(), false);
            assert_eq!(look(&mixed, unknown), all);
        }
    }

    #[test]
    fn capitals_and_spaces_around_it_do_not_make_another_name() {
        assert!(is_same_board_name(" Bugs\u{a0}", "bUGS"));
        assert!(is_same_board_name("\u{dc}ber", "\u{fc}ber"));
        assert!(!is_same_board_name("Bug fixes", "Bugfixes"));
    }

    fn board(id: &str, name: Option<&str>) -> ProjectBoard {
        ProjectBoard {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            position: 0.into(),
            is_home: id == "home",
            created_at: String::new(),
        }
    }

    #[test]
    fn a_name_is_taken_by_every_board_but_the_one_that_gets_it() {
        let boards = [board("home", None), board("bugs", Some("Bugfix"))];
        let taken_by = |name: &str, except: Option<&str>| {
            board_with_name(&boards, name, except).map(|board| board.id.as_str())
        };
        assert_eq!(taken_by(" BUGFIX ", None), Some("bugs"));
        assert_eq!(taken_by("BUGFIX", Some("bugs")), None);
        assert_eq!(taken_by("default", Some("bugs")), Some("home"));
        assert_eq!(taken_by("Spike", None), None);
        assert_eq!(
            board_name_taken_message("Bugfix").english(),
            "A board named \"Bugfix\" already exists."
        );
    }

    #[test]
    fn a_board_that_stays_says_why() {
        let task = |id: u8| json!({ "displayId": id, "title": "A task" });
        let said = |block: serde_json::Value| {
            let block = serde_json::from_value(block).unwrap();
            board_delete_block_message(&block).english()
        };
        let agents = |tasks: serde_json::Value| said(json!({ "kind": "agents", "tasks": tasks }));
        assert_eq!(agents(json!([task(7)])), "An agent is working on #7.");
        assert_eq!(
            agents(json!([task(7), task(12)])),
            "Agents are working on #7, #12."
        );
        let workflows =
            |titles: serde_json::Value| said(json!({ "kind": "workflows", "titles": titles }));
        assert_eq!(
            workflows(json!(["Checkout"])),
            "An unfinished workflow has tasks on this board: \"Checkout\"."
        );
        assert_eq!(
            workflows(json!(["Checkout", "Search"])),
            "Unfinished workflows have tasks on this board: \"Checkout\", \"Search\"."
        );
        let failed =
            json!({ "kind": "task-failed", "displayId": 1234, "reason": "The folder is in use." });
        assert_eq!(
            said(failed),
            "Task #1234 could not be deleted. The folder is in use."
        );
        assert_eq!(
            said(json!({ "kind": "last-board" })),
            "A project keeps at least one board."
        );
        assert_eq!(
            said(json!({ "kind": "tasks-added" })),
            "A task was added to this board while it was being deleted."
        );
        let gone = |count| tasks_already_deleted_message(count).english();
        assert_eq!(gone(1), "1 task was already deleted.");
        assert_eq!(gone(3), "3 tasks were already deleted.");
    }

    #[test]
    fn a_board_without_a_name_has_the_first_ones() {
        let mut board = board("home", None);
        assert_eq!(board_name_of(&board), "Default");
        board.name = Some("Work".to_owned());
        assert_eq!(board_name_of(&board), "Work");
    }
}
