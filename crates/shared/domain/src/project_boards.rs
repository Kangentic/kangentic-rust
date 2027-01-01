//! The names of a project's boards, and the columns of one of them (`project-boards.ts` and `columns-on-board.ts` in
//! `shared/board/` of 0.77.0).

use kangentic_shared_types::{ProjectBoard, Swimlane};

use crate::js::trim;

/// What the home board is called once a project has a second one and nobody named it. It is stored in the database
/// and in `kangentic.json`, so it is the same word in every language of the app, like the name of a new column.
pub const FIRST_BOARD_NAME: &str = "Default";

/// A board's name, or the one it takes when the project gets a second board.
#[must_use]
pub fn board_name_of(board: &ProjectBoard) -> &str {
    board.name.as_deref().unwrap_or(FIRST_BOARD_NAME)
}

/// Whether two names mean the same board. Capitals and the spaces around a name do not tell boards apart.
#[must_use]
pub fn is_same_board_name(left: &str, right: &str) -> bool {
    trim(left).to_lowercase() == trim(right).to_lowercase()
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
    fn capitals_and_spaces_around_it_do_not_make_another_name() {
        assert!(is_same_board_name(" Bugs\u{a0}", "bUGS"));
        assert!(is_same_board_name("\u{dc}ber", "\u{fc}ber"));
        assert!(!is_same_board_name("Bug fixes", "Bugfixes"));
    }

    #[test]
    fn a_board_without_a_name_has_the_first_ones() {
        let mut board = ProjectBoard {
            id: "home".to_owned(),
            name: None,
            position: 0.into(),
            is_home: true,
            created_at: String::new(),
        };
        assert_eq!(board_name_of(&board), "Default");
        board.name = Some("Work".to_owned());
        assert_eq!(board_name_of(&board), "Work");
    }
}
