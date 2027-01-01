//! Which of the two files a change of the board goes to (`split-config.ts`).
//!
//! A value that the local file has goes back there, and the team's file keeps its own. So what one person set up
//! for themselves does not reach the others.

use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{ProjectBoard, Swimlane};
use serde_json::{Value, json};

use super::columns::{
    BoardLanes, FieldRead, StoredBoards, column_field_default, existing_automations, export_boards,
    find_existing_column, read_column_field,
};
use super::format::{all_file_columns, trigger_keys};
use super::json::{is_truthy, json_equal, keys, list, text};
use super::merge::{
    EntryList, EntryPlace, is_ownership_key, local_entries_of, owns_column_automations,
};
use super::sections::{file_columns_of, plan_board_export};
use crate::config::Values;

/// The two files as they should be.
pub(super) struct SplitBoardConfig {
    pub team: Values,
    /// The `columns` of the local file, or None when they stay as they are.
    pub local_columns: Option<Value>,
    /// The same for its `boards`.
    pub local_boards: Option<Value>,
}

pub(super) fn split_board_config(
    stored: &StoredBoards,
    existing_team: Option<&Values>,
    existing_local: Option<&Values>,
    fingerprint: &str,
) -> SplitBoardConfig {
    // With no local columns there is nothing to keep out, and the team's file has all of each board.
    let local = existing_local.filter(|local| all_file_columns(local).next().is_some());
    let Some(local) = local else {
        return SplitBoardConfig {
            team: stored.team_config(existing_team, fingerprint),
            local_columns: None,
            local_boards: None,
        };
    };
    let plan = plan_board_export(stored, existing_team);
    let mut rewritten: HashMap<EntryPlace, Value> = HashMap::new();
    // The entries of columns that had none, by their board.
    let mut added: IndexMap<String, Vec<Value>> = IndexMap::new();
    let team = export_boards(
        &plan,
        existing_team,
        fingerprint,
        |board, existing, is_top| {
            let lanes = stored.board(&board.id);
            let has_column = |id: &Value| id.as_str().is_some_and(|id| lanes.lane(id).is_some());
            let board_id = Value::from(board.id.as_str());
            let entries = local_entries_of(local, Some(&board_id), is_top, has_column);
            let files = Files::new(&lanes, existing, entries);
            let mut team_columns: Vec<Value> = Vec::new();
            for lane in &lanes.lanes {
                let (column, entry) = files.split_lane(lane);
                team_columns.extend(column.map(Value::Object));
                let Some(entry) = entry.map(Value::Object) else {
                    continue;
                };
                match files.entry_place(lane) {
                    Some(place) => {
                        rewritten.insert(place, entry);
                    }
                    None => added.entry(board.id.clone()).or_default().push(entry),
                }
            }
            team_columns
        },
    );

    // The local file keeps its own order and every entry that this write did not touch. One that is no object is among
    // them, because a stray value that somebody wrote by hand is no reason to write the file.
    let next_entries = |entries: Option<&Value>, place: EntryList, added: Option<Vec<Value>>| {
        let entries = list(entries).into_iter().flatten().enumerate();
        let entries =
            entries.map(|(index, entry)| rewritten.get(&(place, index)).unwrap_or(entry).clone());
        Value::from_iter(entries.chain(added.into_iter().flatten()))
    };
    let columns = local.get("columns");
    let next_columns = next_entries(columns, EntryList::Top, added.shift_remove(&plan.top.id));
    let has_next = next_columns.as_array().is_some_and(|next| !next.is_empty());
    let keeps_columns = columns.is_some_and(|columns| json_equal(columns, &next_columns))
        || (list(columns).is_none() && !has_next);

    let boards = local.get("boards");
    let sections = list(boards).into_iter().flatten().enumerate();
    let mut next_boards: Vec<Value> = sections
        .map(|(index, section)| {
            let Some(members) = section.as_object() else {
                return section.clone();
            };
            let added = text(members.get("id")).and_then(|id| added.shift_remove(id));
            let columns = next_entries(members.get("columns"), EntryList::Board(index), added);
            let mut members = members.clone();
            members.insert("columns".to_owned(), columns);
            members.into()
        })
        .collect();
    next_boards.extend(
        added
            .into_iter()
            .map(|(id, columns)| json!({ "id": id, "columns": columns })),
    );
    let has_boards = !next_boards.is_empty();
    let next_boards = Value::from(next_boards);
    let keeps_boards = !has_boards || boards.is_some_and(|boards| json_equal(boards, &next_boards));
    SplitBoardConfig {
        team,
        local_columns: (!keeps_columns).then_some(next_columns),
        local_boards: (!keeps_boards).then_some(next_boards),
    }
}

/// One board as the team's file has it, for a copy that must not carry one person's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamBoardColumns {
    pub columns: Vec<Values>,
    /// The names of the columns that only the local file has. They are not in `columns`.
    pub personal_columns: Vec<String>,
    /// The names of those in `columns` that the local file sets something of. They have the team's value there.
    pub overridden_columns: Vec<String>,
}

/// It does not matter whether the team's file lists the board yet.
pub(super) fn read_team_board_columns(
    stored: &StoredBoards,
    board: &ProjectBoard,
    team: Option<&Values>,
    local: Option<&Values>,
) -> TeamBoardColumns {
    let lanes = stored.board(&board.id);
    let has_column = |id: &Value| id.as_str().is_some_and(|id| lanes.lane(id).is_some());
    let board_id = Value::from(board.id.as_str());
    let entries =
        local.map(|local| local_entries_of(local, Some(&board_id), board.is_home, has_column));
    let existing = file_columns_of(team, board, board.is_home);
    let files = Files::new(&lanes, existing, entries.unwrap_or_default());
    let mut read = TeamBoardColumns {
        columns: Vec::new(),
        personal_columns: Vec::new(),
        overridden_columns: Vec::new(),
    };
    for lane in &lanes.lanes {
        let (column, entry) = files.split_lane(lane);
        let Some(column) = column else {
            read.personal_columns.push(lane.name.clone());
            continue;
        };
        read.columns.push(column);
        if entry.is_some() {
            read.overridden_columns.push(lane.name.clone());
        }
    }
    read
}

/// What the two files have of one board, and which entries of them each column has.
struct Files<'a> {
    board: &'a BoardLanes<'a>,
    team: Vec<&'a Values>,
    /// The entries that are objects, each with its place in the local file.
    local: Vec<(EntryPlace, &'a Values)>,
    /// The place in `local` of a column's entry, by the column's id.
    entry_by_lane: HashMap<&'a str, usize>,
}

impl<'a> Files<'a> {
    fn new(
        board: &'a BoardLanes<'a>,
        existing_team: Option<&'a Vec<Value>>,
        local: Vec<(EntryPlace, &'a Value)>,
    ) -> Self {
        let team = existing_team.into_iter().flatten();
        let local = local.into_iter();
        let mut files = Self {
            board,
            team: team.filter_map(Value::as_object).collect(),
            local: local
                .filter_map(|(place, entry)| Some((place, entry.as_object()?)))
                .collect(),
            entry_by_lane: HashMap::new(),
        };
        for lane in board.lanes.iter().copied() {
            let mut entries = files.local.iter();
            let index = entries.position(|(_, entry)| text(entry.get("id")) == Some(&lane.id));
            if let Some(index) = index {
                files.entry_by_lane.insert(&lane.id, index);
            }
        }
        for lane in board.lanes.iter().copied() {
            if files.entry_by_lane.contains_key(lane.id.as_str()) || files.is_team_lane(lane) {
                continue;
            }
            let entries = files.local.iter().enumerate();
            let index = entries.clone().position(|(index, (_, entry))| {
                !is_truthy(entry.get("id"))
                    && text(entry.get("name")) == Some(&lane.name)
                    && !files
                        .entry_by_lane
                        .values()
                        .any(|claimed| *claimed == index)
            });
            if let Some(index) = index {
                files.entry_by_lane.insert(&lane.id, index);
            }
        }
        files
    }

    fn entry(&self, lane: &Swimlane) -> Option<&'a Values> {
        let index = self.entry_by_lane.get(lane.id.as_str())?;
        self.local.get(*index).map(|(_, entry)| *entry)
    }

    fn entry_place(&self, lane: &Swimlane) -> Option<EntryPlace> {
        let index = self.entry_by_lane.get(lane.id.as_str())?;
        self.local.get(*index).map(|(place, _)| *place)
    }

    /// The team's column with this id. The last one, if there are two.
    fn team_column(&self, id: &str) -> Option<&'a Values> {
        let mut columns = self.team.iter().rev().copied();
        columns.find(|column| text(column.get("id")) == Some(id))
    }

    fn is_team_lane(&self, lane: &Swimlane) -> bool {
        self.team.iter().any(|column| match text(column.get("id")) {
            Some(id) => id == lane.id,
            None => text(column.get("name")) == Some(&lane.name),
        })
    }

    /// Whether only the local file has the column.
    fn is_local_only(&self, lane: &Swimlane) -> bool {
        self.entry_by_lane.contains_key(lane.id.as_str()) && !self.is_team_lane(lane)
    }

    fn local_name(&self, id: &str) -> Option<String> {
        self.board.lane(id).map(|lane| lane.name.clone())
    }

    /// The team's name for a column, which the local file may rename.
    fn team_name(&self, id: &str) -> Option<String> {
        let lane = self.board.lane(id)?;
        let is_renamed = self
            .entry(lane)
            .is_some_and(|entry| entry.contains_key("name"));
        match self.team_column(id) {
            Some(column) if is_renamed => text(column.get("name")).map(str::to_owned),
            _ => Some(lane.name.clone()),
        }
    }

    /// What each file has for the column: the team's, and the local one.
    fn split_lane(&self, lane: &Swimlane) -> (Option<Values>, Option<Values>) {
        let local_entry = self.entry(lane);
        if let Some(local_entry) = local_entry
            && self.is_local_only(lane)
        {
            return (None, Some(self.local_only_entry(lane, local_entry)));
        }

        let existing = self
            .team_column(&lane.id)
            .or_else(|| find_existing_column(&self.team, lane));
        let mut team_column = self.board.column(lane, existing, |id| self.team_name(id));
        let rows_point_local = self.rename_row_targets(&mut team_column);
        let plan_exit_points_local = lane
            .plan_exit_target_id
            .as_deref()
            .and_then(|id| self.board.lane(id))
            .is_some_and(|target| self.is_local_only(target));
        if local_entry.is_none() && !rows_point_local && !plan_exit_points_local {
            return (Some(team_column), None);
        }

        let mut local_keys: IndexSet<&str> = local_entry
            .into_iter()
            .flat_map(keys)
            .map(String::as_str)
            .filter(|key| *key != "id")
            .collect();
        if plan_exit_points_local {
            local_keys.insert("planExitTarget");
        }
        let owns_automations = rows_point_local || local_entry.is_some_and(owns_column_automations);
        for key in local_keys.iter().filter(|key| !is_ownership_key(key)) {
            keep_team_value(&mut team_column, existing, key);
        }
        if owns_automations {
            keep_team_value(&mut team_column, existing, "automations");
        }

        let base = local_entry
            .cloned()
            .unwrap_or_else(|| Values::from_iter([("id".to_owned(), lane.id.as_str().into())]));
        let mut entry = self.merge_local_entry(base, lane, local_keys);
        if owns_automations {
            let automations = self
                .board
                .serialize_automations(lane, existing_automations(local_entry));
            write_owned_automations(&mut entry, local_entry, automations);
        }
        entry.insert("id".to_owned(), lane.id.as_str().into());
        (Some(team_column), Some(entry))
    }

    /// The local file's entry of a column that the team's file does not have.
    fn local_only_entry(&self, lane: &Swimlane, local_entry: &Values) -> Values {
        let mut serialized = self
            .board
            .column(lane, Some(local_entry), |id| self.local_name(id));
        let automations = match serialized.shift_remove("automations") {
            Some(Value::Object(automations)) => Some(automations),
            _ => None,
        };
        let all_keys = keys(local_entry).map(String::as_str);
        let mut entry = self.merge_local_entry(local_entry.clone(), lane, all_keys);
        for (key, value) in serialized {
            let is_default =
                column_field_default(&key).is_some_and(|default| json_equal(&default, &value));
            if !entry.contains_key(&key) && !is_default {
                entry.insert(key, value);
            }
        }
        write_owned_automations(&mut entry, Some(local_entry), automations);
        entry.insert("id".to_owned(), lane.id.as_str().into());
        entry
    }

    /// Puts the column's values in the entry, under these keys only.
    fn merge_local_entry<'key>(
        &self,
        mut entry: Values,
        lane: &Swimlane,
        keys: impl IntoIterator<Item = &'key str>,
    ) -> Values {
        let is_empty =
            |value: &Value| value.is_null() || value.as_str().is_some_and(|value| value.is_empty());
        for key in keys {
            if key == "id" || is_ownership_key(key) {
                continue;
            }
            let value = match read_column_field(lane, key, |id| self.local_name(id)) {
                FieldRead::Unknown => continue,
                FieldRead::Missing => {
                    entry.shift_remove(key);
                    continue;
                }
                FieldRead::Value(value) => value,
            };
            let is_kept = entry.get(key).is_some_and(|existing| {
                (is_empty(existing) && is_empty(&value)) || json_equal(existing, &value)
            });
            if !is_kept {
                entry.insert(key.to_owned(), value);
            }
        }
        entry
    }

    /// Gives each row that moves a task the team's name of its column. Answers whether any row moves one to a
    /// column that only the local file has, which the team's file cannot name.
    fn rename_row_targets(&self, team_column: &mut Values) -> bool {
        let automations = team_column
            .get_mut("automations")
            .and_then(Value::as_object_mut);
        let Some(automations) = automations else {
            return false;
        };
        let mut points_local = false;
        for key in trigger_keys() {
            let rows = automations.get_mut(key).and_then(Value::as_array_mut);
            for row in rows.into_iter().flatten().filter_map(Value::as_object_mut) {
                let Some(name) = text(row.get("targetColumn")) else {
                    continue;
                };
                let Some(target) = self.board.lanes.iter().rev().find(|lane| lane.name == name)
                else {
                    continue;
                };
                if self.is_local_only(target) {
                    points_local = true;
                } else if let Some(team_name) =
                    self.team_name(&target.id).filter(|name| !name.is_empty())
                {
                    row.insert("targetColumn".to_owned(), team_name.into());
                }
            }
        }
        points_local
    }
}

/// Puts the automations in the entry, in the place of what older builds wrote.
fn write_owned_automations(
    entry: &mut Values,
    existing: Option<&Values>,
    automations: Option<Values>,
) {
    let previous = existing.and_then(|existing| existing.get("automations"));
    let has_legacy_message = existing.is_some_and(|existing| existing.contains_key("autoCommand"));
    if automations.is_none() && previous.is_none() && !has_legacy_message {
        return;
    }
    let next = Value::Object(automations.unwrap_or_default());
    if previous.is_some_and(|previous| json_equal(previous, &next)) {
        return;
    }
    entry.insert("automations".to_owned(), next);
    entry.shift_remove("autoCommand");
    entry.shift_remove("autoCommandMode");
}

/// Leaves the team's own value under a key that the local file has.
fn keep_team_value(team_column: &mut Values, existing: Option<&Values>, key: &str) {
    let value = existing.and_then(|existing| existing.get(key));
    if key == "name" {
        if let Some(name) = value.filter(|name| name.is_string()) {
            team_column.insert(key.to_owned(), name.clone());
        }
        return;
    }
    match value {
        Some(value) => {
            team_column.insert(key.to_owned(), value.clone());
        }
        None => {
            team_column.shift_remove(key);
        }
    }
}
