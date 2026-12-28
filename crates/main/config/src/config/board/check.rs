//! What keeps a whole file from being applied (`validateBoardConfig`).

use kangentic_i18n::{Text, text};
use serde_json::Value;

use super::json::{is_malformed_list, is_same, is_truthy, list};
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
    if is_malformed_list(config.get("columns")) {
        return Some(text!(
            "kangentic.json has a columns value that is not a list."
        ));
    }
    let columns = list(config.get("columns")).filter(|columns| !columns.is_empty());
    let Some(columns) = columns else {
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

    if let Some(name) = repeated_name(columns) {
        return Some(text!(
            "kangentic.json has duplicate column name \"{columnName}\".",
            columnName = shown(name)
        ));
    }
    repeated_name(actions).map(|name| {
        text!(
            "kangentic.json has duplicate action name \"{actionName}\".",
            actionName = shown(name)
        )
    })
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
    use kangentic_port_fixtures::load;

    #[test]
    fn refuses_what_the_original_refuses() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-validate") {
            case.assert_returns(&validate_board_config(&case.argument(0), Text::english));
        }
    }
}
