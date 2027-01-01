//! The local file over the team's (`mergeBoardConfigs`).

use std::collections::HashMap;

use serde_json::Value;

use super::format::{other_board_sections, trigger_keys};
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

/// One of the lists of columns in the local file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum EntryList {
    Top,
    /// The place in `boards`.
    Board(usize),
}

/// Where an entry stands in the local file.
pub(super) type EntryPlace = (EntryList, usize);

/// The entries of the local file for one board, as they are written. Those of the home board are the `columns` at
/// the top, and any that are still under `boards` from before it was the home board. Those of another one are its
/// section's, and any that are still at the top from when it was the home board: the ones of a column that it has.
pub(super) fn local_entries_of<'a>(
    local: &'a Values,
    board_id: Option<&Value>,
    is_top: bool,
    has_column: impl Fn(&Value) -> bool,
) -> Vec<(EntryPlace, &'a Value)> {
    let of = |entries: Option<&'a Value>, place: EntryList| {
        let entries = list(entries).into_iter().flatten().enumerate();
        entries.map(move |(index, entry)| ((place, index), entry))
    };
    let is_own = |entry: &Value| entry.get("id").is_some_and(&has_column);
    let mut own: Vec<_> = of(local.get("columns"), EntryList::Top)
        .filter(|(_, entry)| is_top || is_own(entry))
        .collect();
    let mut sections = list(local.get("boards")).into_iter().flatten().enumerate();
    let section = sections.find(|(_, section)| {
        board_id.is_some() && section.is_object() && is_same(section.get("id"), board_id)
    });
    if let Some((index, section)) = section {
        own.extend(of(section.get("columns"), EntryList::Board(index)));
    }
    own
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
    let has_id = |columns: Option<&Value>, id: &Value| {
        objects(columns).any(|column| is_same(column.get("id"), Some(id)))
    };
    let top = team.get("columns");
    let top_id = team.get("board").and_then(|board| board.get("id"));
    let mut entries = local_entries_of(local, top_id, true, |_| true);
    // Another board has the column now, so it is not one that only this computer has.
    entries.retain(|(_, entry)| {
        let id = entry.get("id");
        !id.is_some_and(|id| {
            other_board_sections(team).any(|section| has_id(section.get("columns"), id))
        })
    });
    if let Some(columns) = merge_columns(top, &entries) {
        merged.insert("columns".to_owned(), columns.into());
    }
    let sections = merged.get_mut("boards").and_then(Value::as_array_mut);
    for section in sections
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let columns = section.get("columns");
        let entries = local_entries_of(local, section.get("id"), false, |id| has_id(columns, id));
        if let Some(columns) = merge_columns(columns, &entries) {
            section.insert("columns".to_owned(), columns.into());
        }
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

/// The team's columns of one board with this computer's entries in them. None when they stay as they are.
fn merge_columns(team: Option<&Value>, entries: &[(EntryPlace, &Value)]) -> Option<Vec<Value>> {
    let is_readable = list(team)?.iter().all(Value::is_object);
    let entries = entries.iter().filter_map(|(_, entry)| entry.as_object());
    let entries: Vec<&Values> = entries.collect();
    if entries.is_empty() || !is_readable {
        return None;
    }
    let mut used_ids: Vec<&Value> = Vec::new();
    let mut local_names: HashMap<&str, &str> = HashMap::new();
    let mut merged: Vec<(Values, Option<&Values>)> = Vec::new();
    for column in objects(team) {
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
    Some(columns)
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
    use crate::config::board::tests::recorded;

    #[test]
    fn puts_the_local_file_over_the_teams() {
        for case in recorded("board-merge") {
            case.assert_returns(&merge_board_configs(&case.argument(0), &case.argument(1)));
        }
    }
}
