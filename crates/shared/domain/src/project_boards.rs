//! The names of a project's boards (`shared/board/project-boards.ts` of 0.77.0).

use kangentic_shared_types::ProjectBoard;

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

#[cfg(test)]
mod tests {
    use super::*;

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
