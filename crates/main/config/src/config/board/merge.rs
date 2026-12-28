//! The local file over the team's (`mergeBoardConfigs`).

use std::collections::HashMap;

use serde_json::Value;

use super::format::trigger_keys;
use super::json::{is_nothing, is_same, is_truthy, list, objects, spread, text};
use crate::config::Values;

/// The keys that say what a column's automations are. A local entry with one of them has them all.
const AUTOMATION_OWNERSHIP_KEYS: [&str; 3] = ["automations", "autoCommand", "autoCommandMode"];

pub(crate) fn is_ownership_key(key: &str) -> bool {
    AUTOMATION_OWNERSHIP_KEYS.contains(&key)
}

/// Whether a local entry has automations of its own.
pub(crate) fn owns_column_automations(entry: &Values) -> bool {
    AUTOMATION_OWNERSHIP_KEYS
        .iter()
        .any(|key| entry.contains_key(*key))
}

/// The board as this computer shows it.
///
/// A list of the team's that cannot be read stays as it is, so that [`validate_board_config`] says so. A local
/// entry that is no object is passed over.
///
/// [`validate_board_config`]: super::validate_board_config
#[must_use]
pub fn merge_board_configs(team: &Values, local: &Values) -> Values {
    let mut merged = team.clone();
    let team_columns =
        list(team.get("columns")).filter(|columns| columns.iter().all(Value::is_object));
    if team_columns.is_some() && list(local.get("columns")).is_some() {
        merged.insert("columns".to_owned(), merge_columns(team, local).into());
    }
    let same_id = |left: &Values, right: &Values| {
        is_truthy(left.get("id")) && is_same(left.get("id"), right.get("id"))
    };
    merge_list(&mut merged, local, "actions", same_id);
    merge_list(&mut merged, local, "transitions", |left, right| {
        is_same(left.get("from"), right.get("from")) && is_same(left.get("to"), right.get("to"))
    });
    for key in ["defaultBaseBranch", "stopScript", "serve"] {
        if let Some(value) = local.get(key) {
            merged.insert(key.to_owned(), value.clone());
        }
    }
    merge_list(&mut merged, local, "shortcuts", same_id);
    merged
}

fn merge_columns(team: &Values, local: &Values) -> Vec<Value> {
    let entries: Vec<&Values> = objects(local.get("columns")).collect();
    let mut used_ids: Vec<&Value> = Vec::new();
    let mut local_names: HashMap<&str, &str> = HashMap::new();
    let mut merged: Vec<(Values, Option<&Values>)> = Vec::new();
    for column in objects(team.get("columns")) {
        let id = column.get("id").filter(|id| is_truthy(Some(id)));
        used_ids.extend(id);
        let entry = entries
            .iter()
            .copied()
            .find(|entry| id.is_some() && is_same(entry.get("id"), id));
        if let Some(local_name) = entry.and_then(|entry| text(entry.get("name")))
            && let Some(team_name) = text(column.get("name"))
            && local_name != team_name
        {
            local_names.insert(team_name, local_name);
        }
        let column = entry.map_or_else(|| column.clone(), |entry| spread(column, entry));
        merged.push((column, entry));
    }
    if !local_names.is_empty() {
        for (column, entry) in &mut merged {
            rename_team_pointers(column, *entry, &local_names);
        }
    }

    let only_local = entries.into_iter().filter(|entry| {
        let id = entry.get("id");
        let is_used = used_ids.iter().any(|used| is_same(Some(used), id));
        !is_used && text(entry.get("name")).is_some()
    });
    let mut columns: Vec<Value> = merged
        .into_iter()
        .map(|(column, _)| column.into())
        .collect();
    let done = columns
        .iter()
        .position(|column| text(column.get("role")) == Some("done"));
    let place = done.unwrap_or(columns.len());
    columns.splice(place..place, only_local.map(|entry| entry.clone().into()));
    columns
}

/// The team's file names a column by the team's name for it. Where the local file renames one, its name goes into
/// what came from the team, so that it still finds the column.
fn rename_team_pointers(
    column: &mut Values,
    entry: Option<&Values>,
    local_names: &HashMap<&str, &str>,
) {
    let local_name = |name: Option<&Value>| local_names.get(text(name)?).copied();
    if !entry.is_some_and(|entry| entry.contains_key("planExitTarget"))
        && let Some(name) = local_name(column.get("planExitTarget"))
    {
        column.insert("planExitTarget".to_owned(), name.into());
    }
    if entry.is_some_and(owns_column_automations) {
        return;
    }
    let Some(automations) = column.get_mut("automations").and_then(Value::as_object_mut) else {
        return;
    };
    for key in trigger_keys() {
        let rows = automations.get_mut(key).and_then(Value::as_array_mut);
        for row in rows.into_iter().flatten().filter_map(Value::as_object_mut) {
            if let Some(name) = local_name(row.get("targetColumn")) {
                row.insert("targetColumn".to_owned(), name.into());
            }
        }
    }
}

/// Puts each local entry in the place of the team's that `is_match` finds, or after the last.
fn merge_list(
    merged: &mut Values,
    local: &Values,
    key: &str,
    is_match: impl Fn(&Values, &Values) -> bool,
) {
    let team = merged.get(key);
    let is_readable =
        is_nothing(team) || list(team).is_some_and(|team| team.iter().all(Value::is_object));
    if !is_readable || list(local.get(key)).is_none() {
        return;
    }
    let mut entries: Vec<Values> = objects(team).cloned().collect();
    for entry in objects(local.get(key)) {
        match entries
            .iter_mut()
            .find(|candidate| is_match(candidate, entry))
        {
            Some(candidate) => candidate.clone_from(entry),
            None => entries.push(entry.clone()),
        }
    }
    let entries: Vec<Value> = entries.into_iter().map(Value::Object).collect();
    merged.insert(key.to_owned(), entries.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn puts_the_local_file_over_the_teams() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-merge") {
            case.assert_returns(&merge_board_configs(&case.argument(0), &case.argument(1)));
        }
    }
}
