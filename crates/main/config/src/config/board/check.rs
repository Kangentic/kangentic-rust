//! What keeps a whole file from being applied (`validateBoardConfig`).

use std::collections::{HashMap, HashSet};

use kangentic_i18n::{Text, text};
use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::project_boards::FIRST_BOARD_NAME;
use serde_json::Value;

use super::format::other_board_sections;
use super::json::{
    is_malformed_list, is_nothing, is_same, is_truthy, list, object, text as text_of,
};
use super::warnings::{Translate, shown};
use crate::config::Values;

/// Why the board keeps what the database has, or None when the file can be applied.
#[must_use]
pub fn validate_board_config(config: &Values, translate: Translate) -> Option<String> {
    let problem = translate(&problem_of(config)?);
    Some(translate(&text!(
        "{problem} Board loaded from local database.",
        problem = problem
    )))
}

fn problem_of(config: &Values) -> Option<Text> {
    if !is_truthy(config.get("version")) {
        return Some(text!("kangentic.json is missing the version field."));
    }
    if let Some(problem) =
        column_list_problem(config.get("columns")).or_else(|| board_list_problem(config))
    {
        return Some(problem);
    }

    if is_malformed_list(config.get("actions")) {
        return Some(text!(
            "kangentic.json has an actions value that is not a list."
        ));
    }
    let actions = list(config.get("actions")).map_or(&[] as &[Value], Vec::as_slice);
    if !actions.iter().all(Value::is_object) {
        return Some(text!("kangentic.json has an action that is not an object."));
    }

    if is_malformed_list(config.get("transitions")) {
        return Some(text!(
            "kangentic.json has a transitions value that is not a list."
        ));
    }
    for transition in list(config.get("transitions")).into_iter().flatten() {
        if !transition.is_object() {
            return Some(text!(
                "kangentic.json has a transition that is not an object."
            ));
        }
        if !transition.get("actions").is_some_and(Value::is_array) {
            return Some(text!(
                "kangentic.json has a transition whose actions is not a list."
            ));
        }
    }

    let others = other_board_sections(config).map(|section| section.get("columns"));
    for columns in [config.get("columns")].into_iter().chain(others) {
        if let Some(name) = list(columns).and_then(|columns| repeated_name(columns)) {
            return Some(text!(
                "kangentic.json has duplicate column name \"{columnName}\".",
                columnName = shown(name)
            ));
        }
    }
    repeated_name(actions).map(|name| {
        text!(
            "kangentic.json has duplicate action name \"{actionName}\".",
            actionName = shown(name)
        )
    })
}

/// What is wrong with the `columns` of one board.
fn column_list_problem(columns: Option<&Value>) -> Option<Text> {
    if is_malformed_list(columns) {
        return Some(text!(
            "kangentic.json has a columns value that is not a list."
        ));
    }
    let Some(columns) = list(columns).filter(|columns| !columns.is_empty()) else {
        return Some(text!("kangentic.json has no columns defined."));
    };
    for column in columns {
        if !column.is_object() {
            return Some(text!("kangentic.json has a column that is not an object."));
        }
        if !column.get("name").is_some_and(Value::is_string) {
            return Some(text!("kangentic.json has a column with no name."));
        }
    }
    None
}

/// What is wrong with the `board` and the `boards` of the file. One bad board keeps out the whole file, because to
/// pass over it alone would read as its delete.
fn board_list_problem(config: &Values) -> Option<Text> {
    let home = config.get("board").filter(|home| !is_nothing(Some(home)));
    if home.is_some_and(|home| !home.is_object()) {
        return Some(text!(
            "kangentic.json has a board value that is not an object."
        ));
    }
    let is_text = |value: Option<&Value>| is_nothing(value) || value.is_some_and(Value::is_string);
    let has_text_identity = |board: &Values| is_text(board.get("name")) && is_text(board.get("id"));
    let bad_identity = || {
        Some(text!(
            "kangentic.json has a board whose name or id is not text."
        ))
    };
    let home = object(home);
    if home.is_some_and(|home| !has_text_identity(home)) {
        return bad_identity();
    }
    if is_malformed_list(config.get("boards")) {
        return Some(text!(
            "kangentic.json has a boards value that is not a list."
        ));
    }
    let others = list(config.get("boards"))?;

    let mut names: HashSet<String> = HashSet::new();
    let mut ids: HashSet<&str> = HashSet::new();
    let mut board_by_column: HashMap<&str, usize> = HashMap::new();
    for index in 0..=others.len() {
        let board = match index.checked_sub(1) {
            None => home,
            Some(other) => {
                let Some(board) = object(others.get(other)) else {
                    return Some(text!("kangentic.json has a board that is not an object."));
                };
                Some(board)
            }
        };
        if board.is_some_and(|board| !has_text_identity(board)) {
            return bad_identity();
        }
        let of = |key: &str| board.and_then(|board| board.get(key));
        let written_name = trim(text_of(of("name")).unwrap_or_default());
        if written_name.is_empty() && index > 0 {
            return Some(text!("kangentic.json has a board with no name."));
        }
        // The home board may have no name yet, and gets this one.
        let name = if written_name.is_empty() {
            FIRST_BOARD_NAME
        } else {
            written_name
        };
        if !names.insert(name.to_lowercase()) {
            return Some(text!(
                "kangentic.json has duplicate board name \"{boardName}\".",
                boardName = name
            ));
        }
        if text_of(of("id")).is_some_and(|id| !ids.insert(id)) {
            return Some(text!("kangentic.json has two boards with the same id."));
        }
        let columns = if index == 0 {
            config.get("columns")
        } else {
            of("columns")
        };
        if let Some(problem) = column_list_problem(columns) {
            return Some(problem);
        }
        for column in list(columns).into_iter().flatten() {
            let Some(id) = text_of(column.get("id")) else {
                continue;
            };
            if *board_by_column.entry(id).or_insert(index) != index {
                return Some(text!(
                    "kangentic.json uses one column id for \"{columnName}\" on two boards. Remove the id from the copy.",
                    columnName = shown(column.get("name"))
                ));
            }
        }
    }
    None
}

/// The first name that is there before. Two rows with no name have the same one.
fn repeated_name(rows: &[Value]) -> Option<Option<&Value>> {
    let names: Vec<Option<&Value>> = rows.iter().map(|row| row.get("name")).collect();
    let is_repeated = |(index, name): &(usize, &Option<&Value>)| {
        names[..*index]
            .iter()
            .any(|earlier| is_same(*earlier, **name))
    };
    names
        .iter()
        .enumerate()
        .find(is_repeated)
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::board::tests::recorded;

    #[test]
    fn refuses_what_the_original_refuses() {
        for case in recorded("board-validate") {
            case.assert_returns(&validate_board_config(&case.argument(0), Text::english));
        }
    }
}
