//! Makes a project's columns what the board's files say (`apply-config.ts`).
//!
//! A value of the wrong type goes to the database as it is in the original. A number becomes the text the
//! database makes of it, and anything else fails the whole apply.

use std::collections::{HashMap, HashSet};

use kangentic_database::{Stamps, write_transaction};
use kangentic_db_repositories::{
    ActionRepository, AutomationRepository, BoardRepository, FailureLog, RepositoryError,
    SwimlanePlacement, SwimlaneRepository, delete_swimlane_row_with_references,
};
use kangentic_i18n::{Text, Value as Shown, text};
use kangentic_shared_content::automations::filter::BOARD_FILTER_SHAPE;
use kangentic_shared_content::automations::first_message::{
    FirstMessageConditionProblem, FirstMessageFields, read_first_message_config,
};
use kangentic_shared_domain::js::stringify;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    ActionCreateInput, ActionUpdateInput, AutoCommandMode, Number, OrUnknown, PermissionMode,
    PlanApproval, SessionSpawnStrategy, SessionTarget, Swimlane, SwimlaneCreateInput, SwimlaneRole,
    SwimlaneUpdateInput,
};
use rusqlite::{Connection, ffi};
use serde_json::{Value, json};

use super::automations::{
    AutomationReading, UniqueName, declares_automations, is_automation_aware,
    plan_column_automations,
};
use super::check::validate_board_config;
use super::columns::column_field_default;
use super::format::{
    LegacyKey, describe_version, file_names_boards, is_newer_file_format, newer_format_reason,
    renamed_permission_mode,
};
use super::json::{is_nothing, is_truthy, list, objects, string_of, text};
use super::priorities::PriorityLevel;
use super::sections::{
    BoardSection, claim_board_sections, is_unknown_board_file, unknown_board_reason,
    with_local_columns_on_their_board,
};
use super::warnings::{Translate, Warnings, quoted, shown};
use crate::config::Values;

/// The fields a column gets the default of, by the column's id: each was in the local file and is there no more.
pub(crate) type ColumnFieldResets = HashMap<String, HashSet<String>>;

/// What an apply needs besides the file.
pub(crate) struct ApplyContext<'a> {
    pub connection: &'a Connection,
    pub stamps: &'a dyn Stamps,
    pub log: &'a dyn FailureLog,
    pub priority_levels: &'a [PriorityLevel],
    pub translate: Translate,
    pub unique_name: &'a UniqueName,
}

/// A board that the file's list leaves out, and the columns it had here. Those with tasks left are among them.
pub(crate) struct DroppedBoard {
    pub id: String,
    pub column_ids: Vec<String>,
}

pub(crate) struct Applied {
    pub warnings: Vec<String>,
    /// False when the file as a whole cannot be used.
    pub is_applied: bool,
    pub dropped_boards: Vec<DroppedBoard>,
}

/// Makes the database's boards, columns, automations, actions and transitions what the file says, all or nothing.
///
/// `team` is the team's file alone, when `config` has the local one over it.
pub(crate) fn apply_board_config(
    context: &ApplyContext<'_>,
    mut config: Values,
    team: Option<&Values>,
    resets: &ColumnFieldResets,
) -> Result<Applied, RepositoryError> {
    let refused = |problem: String| Applied {
        warnings: vec![problem],
        is_applied: false,
        dropped_boards: Vec::new(),
    };
    let boards = BoardRepository::new(context.connection, context.stamps);
    let swimlanes = SwimlaneRepository::new(context.connection, context.stamps);
    let of_team = team.unwrap_or(&config);
    if validate_board_config(of_team, context.translate).is_none() {
        let (known, lanes) = (boards.list()?, swimlanes.list_all()?);
        if is_unknown_board_file(&known, &lanes, of_team) {
            return Ok(refused((context.translate)(&unknown_board_reason())));
        }
        if let Some(team) = team {
            config = with_local_columns_on_their_board(&known, &lanes, team, config);
        }
    }
    if let Some(problem) = validate_board_config(&config, context.translate) {
        return Ok(refused(problem));
    }
    let version = config.get("version");
    let mut apply = Apply {
        context,
        version,
        resets,
        warnings: Warnings::new(context.translate),
        boards,
        swimlanes,
        actions: ActionRepository::new(context.connection, context.stamps),
    };
    apply.warn_of_format(&config);
    let actions: Vec<&Values> = if LegacyKey::Actions.is_readable(version) {
        objects(config.get("actions")).collect()
    } else {
        Vec::new()
    };
    let transitions: Vec<&Values> = if LegacyKey::Transitions.is_readable(version) {
        objects(config.get("transitions")).collect()
    } else {
        Vec::new()
    };
    let dropped_boards = write_transaction(context.connection, |_| {
        // A change of a board that this file does not list still has to reach a file.
        let needing_write = apply.boards.ids_needing_write()?;
        let lanes = apply.swimlanes.list_all()?;
        let of_team = team.unwrap_or(&config);
        let mut sections = claim_board_sections(&apply.boards, &lanes, &config, of_team)?;
        let existing = apply.swimlanes.list_all()?;
        let is_automation_aware = apply.is_automation_aware(&sections);
        for section in &mut sections {
            apply.normalize_columns(&mut section.columns);
            apply.add_system_columns(section, &existing);
            apply.write_columns(section, &existing)?;
        }
        if let Some(is_aware) = is_automation_aware {
            apply.write_automations(&sections, is_aware)?;
        }

        let is_listed = |id: &String| sections.iter().any(|section| section.board_id == *id);
        let names_boards = file_names_boards(Some(&config));
        // Whoever wrote the file deleted the board that its list leaves out, unless that one has a change that never
        // reached a file.
        let mut dropped: Vec<String> = Vec::new();
        if names_boards {
            let boards = apply.boards.list()?.into_iter().map(|board| board.id);
            dropped.extend(boards.filter(|id| !is_listed(id) && !needing_write.contains(id)));
        }
        apply.remove_columns(&sections, &existing, &dropped)?;
        for id in &dropped {
            apply.boards.delete_if_empty(id)?;
        }
        apply.write_actions(&actions)?;
        apply.write_transitions(&transitions, &sections)?;
        apply.write_plan_exit_targets(&sections)?;
        // The file has the boards that it lists, so nothing of theirs is left to write.
        let mut still_needing_write = needing_write;
        still_needing_write.retain(|id| !names_boards || !is_listed(id));
        apply.boards.set_needing_write(&still_needing_write)?;
        let dropped = dropped.into_iter().map(|id| {
            let columns = existing.iter().filter(|lane| lane.board_id == id);
            DroppedBoard {
                column_ids: columns.map(|lane| lane.id.clone()).collect(),
                id,
            }
        });
        Ok::<Vec<_>, RepositoryError>(dropped.collect())
    })?;
    Ok(Applied {
        warnings: apply.warnings.lines,
        is_applied: true,
        dropped_boards,
    })
}

struct Apply<'a> {
    context: &'a ApplyContext<'a>,
    version: Option<&'a Value>,
    resets: &'a ColumnFieldResets,
    warnings: Warnings,
    boards: BoardRepository<'a>,
    swimlanes: SwimlaneRepository<'a>,
    actions: ActionRepository<'a>,
}

impl Apply<'_> {
    fn warn_of_format(&mut self, config: &Values) {
        if is_newer_file_format(self.version) {
            self.warnings.push(&newer_format_reason(self.version));
        }
        for (key, legacy) in [
            ("actions", LegacyKey::Actions),
            ("transitions", LegacyKey::Transitions),
        ] {
            if config.contains_key(key) && !legacy.is_readable(self.version) {
                self.warnings.push(&text!(
                    "kangentic.json uses {key}, which file format {version} no longer reads. Skipped.",
                    key = key,
                    version = describe_version(self.version),
                ));
            }
        }
        if !LegacyKey::ShortcutDisplay.is_readable(self.version)
            && objects(config.get("shortcuts")).any(|shortcut| shortcut.contains_key("display"))
        {
            self.warnings.push(&text!(
                "kangentic.json uses a shortcut display, which file format {version} no longer reads. Every shortcut shows in the header and the menu.",
                version = describe_version(self.version),
            ));
        }
    }

    fn normalize_columns(&mut self, columns: &mut [Values]) {
        // Before 0.74.0, To Do was called Backlog.
        for column in &mut *columns {
            if text(column.get("role")) == Some("backlog") {
                column.insert("role".to_owned(), "todo".into());
                if text(column.get("name")) == Some("Backlog") {
                    column.insert("name".to_owned(), "To Do".into());
                }
            }
        }
        for column in &mut *columns {
            let Some(role) = column.get("role") else {
                continue;
            };
            if SwimlaneRole::normalize(role).is_some() {
                continue;
            }
            if !role.is_null() {
                self.warnings.push(&text!(
                    "Column \"{columnName}\" has an unknown role \"{role}\". Treated as a custom column.",
                    columnName = shown(column.get("name")),
                    role = string_of(role),
                ));
            }
            column.shift_remove("role");
        }
        for column in columns {
            let column_name = shown(column.get("name"));
            if column.contains_key("permissionStrategy")
                && !LegacyKey::PermissionStrategy.is_readable(self.version)
            {
                self.warnings.push(&text!(
                    "Column \"{columnName}\" uses permissionStrategy, which file format {version} no longer reads. Kept its current permission mode.",
                    columnName = column_name.clone(),
                    version = describe_version(self.version),
                ));
            }
            if renamed_permission_mode(column.get("permissionMode")).is_some()
                && !LegacyKey::PermissionValue.is_readable(self.version)
            {
                self.warnings.push(&text!(
                    "Column \"{columnName}\" uses an old permissionMode value, which file format {version} no longer reads. Kept its current permission mode.",
                    columnName = column_name,
                    version = describe_version(self.version),
                ));
                column.shift_remove("permissionMode");
            }
        }
    }

    /// Every board has To Do first and Done last.
    fn add_system_columns(&mut self, section: &mut BoardSection, existing: &[Swimlane]) {
        let BoardSection { board_id, columns } = section;
        let with_role = |role: SwimlaneRole| {
            existing.iter().find(|lane| {
                lane.board_id == *board_id
                    && lane.role.as_ref().and_then(OrUnknown::known) == Some(role)
            })
        };
        let place = |columns: &[Values], role: &str| {
            columns
                .iter()
                .position(|column| text(column.get("role")) == Some(role))
        };
        let made = |lane: Option<&Swimlane>, value: Value| {
            let mut column = match value {
                Value::Object(column) => column,
                _ => Values::new(),
            };
            if let Some(lane) = lane {
                column.insert("id".to_owned(), lane.id.as_str().into());
                column.insert("name".to_owned(), lane.name.as_str().into());
            }
            column
        };
        if place(columns, "todo").is_none() {
            let column =
                json!({ "name": "To Do", "role": "todo", "icon": "layers", "color": "#6b7280" });
            columns.insert(0, made(with_role(SwimlaneRole::Todo), column));
            self.warnings.push(&text!(
                "kangentic.json is missing a To Do column. Added default."
            ));
        }
        if place(columns, "done").is_none() {
            let column = json!({ "name": "Done", "role": "done", "icon": "circle-check-big", "color": "#10b981" });
            columns.push(made(with_role(SwimlaneRole::Done), column));
            self.warnings.push(&text!(
                "kangentic.json is missing a done column. Added default."
            ));
        }
        if let Some(index) = place(columns, "todo").filter(|index| *index > 0) {
            let column = columns.remove(index);
            columns.insert(0, column);
            self.warnings
                .push(&text!("To Do column must be first. Position corrected."));
        }
        let last = columns.len() - 1;
        if let Some(index) = place(columns, "done").filter(|index| *index < last) {
            let column = columns.remove(index);
            columns.push(column);
            self.warnings
                .push(&text!("Done column must be last. Position corrected."));
        }
    }

    fn write_columns(
        &mut self,
        section: &BoardSection,
        existing: &[Swimlane],
    ) -> Result<(), RepositoryError> {
        for (index, column) in section.columns.iter().enumerate() {
            let id = text(column.get("id"));
            let lane = existing
                .iter()
                .find(|lane| id.is_some_and(|id| !id.is_empty() && id == lane.id));
            let column = &stored_texts(self.context.connection, column, lane.is_none())?;
            let (first_message, problem) =
                read_first_message(column, lane, self.context.priority_levels);
            if let Some(problem) = problem {
                self.warnings
                    .push(&first_message_warning(shown(column.get("name")), problem));
            }
            let Some(lane) = lane else {
                let board_id = &section.board_id;
                create_column(&self.swimlanes, board_id, column, index, first_message)?;
                continue;
            };
            if lane.board_id != section.board_id {
                self.swimlanes.set_board(&lane.id, &section.board_id)?;
            }
            let fields = ColumnFields {
                column,
                lane: Some(lane),
                resets: self.resets.get(&lane.id),
            };
            self.swimlanes
                .update(fields.update(&lane.id, position_of(index), first_message))?;
        }
        Ok(())
    }

    fn is_reset(&self, column_id: &str, key: &str) -> bool {
        self.resets
            .get(column_id)
            .is_some_and(|keys| keys.contains(key))
    }

    /// Whether a column without automations has none, or None when the file says nothing of any.
    fn is_automation_aware(&self, sections: &[BoardSection]) -> Option<bool> {
        let columns = || sections.iter().flat_map(|section| &section.columns);
        let has_reset = |column: &Values| {
            text(column.get("id")).is_some_and(|id| self.is_reset(id, "automations"))
        };
        (declares_automations(columns()) || columns().any(has_reset))
            .then(|| is_automation_aware(columns()))
    }

    /// It runs once the columns of all boards are there. A column that moved to another board can have left its name to
    /// a new one.
    fn write_automations(
        &mut self,
        sections: &[BoardSection],
        is_aware: bool,
    ) -> Result<(), RepositoryError> {
        let automations = AutomationRepository::new(
            self.context.connection,
            self.context.stamps,
            self.context.log,
        );
        let reading = AutomationReading {
            format_version: self.version,
            priority_levels: self.context.priority_levels,
            translate: self.context.translate,
            unique_name: self.context.unique_name,
        };
        for section in sections {
            let lanes = self.swimlanes.list_for_board(&section.board_id)?;
            for column in &section.columns {
                let id = column.get("id").filter(|id| is_truthy(Some(id)));
                let lane = match id {
                    Some(id) => lanes.iter().find(|lane| id.as_str() == Some(&lane.id)),
                    None => named(&lanes, column.get("name")),
                };
                let Some(lane) = lane else {
                    continue;
                };
                let says_some =
                    column.contains_key("autoCommand") || column.contains_key("automations");
                if !is_aware && !says_some && !self.is_reset(&lane.id, "automations") {
                    continue;
                }
                let plan = plan_column_automations(column, reading);
                self.warnings.lines.extend(plan.warnings);
                if !plan.keep_existing {
                    automations.replace_for_column(&lane.id, &plan.rows)?;
                }
            }
        }
        Ok(())
    }

    /// Removes the columns that the file does not have, and those of the `dropped` boards. One that still has tasks
    /// stays as a ghost.
    fn remove_columns(
        &self,
        sections: &[BoardSection],
        existing: &[Swimlane],
        dropped: &[String],
    ) -> Result<(), RepositoryError> {
        let mut ids: HashSet<&str> = HashSet::new();
        // A board with no ids at all was written by hand, and removes nothing.
        let mut boards_with_ids: HashSet<&str> = HashSet::new();
        for section in sections {
            for id in section.columns.iter().filter_map(|column| column.get("id")) {
                if is_truthy(Some(id)) {
                    boards_with_ids.insert(&section.board_id);
                    ids.extend(id.as_str());
                }
            }
        }
        let removed = existing
            .iter()
            .filter(|lane| !lane.is_ghost)
            .filter(|lane| {
                dropped.contains(&lane.board_id) || boards_with_ids.contains(&*lane.board_id)
            })
            .filter(|lane| !ids.contains(&*lane.id));
        for lane in removed {
            let sql = "SELECT COUNT(*) FROM tasks WHERE swimlane_id = ?";
            let connection = self.context.connection;
            let tasks: i64 = connection.query_row(sql, [&lane.id], |row| row.get(0))?;
            if tasks > 0 {
                self.swimlanes.set_ghost(&lane.id, true)?;
            } else {
                delete_swimlane_row_with_references(connection, &lane.id)?;
            }
        }
        self.swimlanes.delete_empty_ghosts()?;
        Ok(())
    }

    fn write_actions(&self, file_actions: &[&Values]) -> Result<(), RepositoryError> {
        let existing = self.actions.list()?;
        // None is a key that is not there, and `Some(None)` a null.
        let stored = |action: &Values, key: &str| {
            let value = action.get(key);
            value
                .map(|value| stored_text(self.context.connection, value))
                .transpose()
        };
        for action in file_actions {
            let config_json = action.get("config").map(stringify);
            let known = existing.iter().find(|existing| {
                text(action.get("id")) == Some(&existing.id) && !existing.id.is_empty()
            });
            let id = if known.is_none() {
                stored(action, "id")?.flatten()
            } else {
                None
            };
            let (name, kind) = (stored(action, "name")?, stored(action, "type")?);
            if let Some(known) = known {
                let given = |value: Option<Option<String>>, column| {
                    value
                        .map(|value| value.ok_or_else(|| missing(column)))
                        .transpose()
                };
                self.actions.update(&ActionUpdateInput {
                    id: known.id.clone(),
                    name: given(name, "name")?,
                    r#type: given(kind, "type")?.map(|kind| OrUnknown::from_text(&kind)),
                    config_json,
                })?;
                continue;
            }
            let input = ActionCreateInput {
                name: name.flatten().ok_or_else(|| missing("name"))?,
                r#type: OrUnknown::from_text(&kind.flatten().ok_or_else(|| missing("type"))?),
                config_json: config_json.ok_or_else(|| missing("config_json"))?,
            };
            self.actions.create(&input, id.as_deref())?;
        }
        let ids: Vec<&Value> = file_actions
            .iter()
            .filter_map(|action| action.get("id"))
            .filter(|id| is_truthy(Some(id)))
            .collect();
        for action in existing {
            if !ids.is_empty() && !ids.iter().any(|id| id.as_str() == Some(&action.id)) {
                self.actions.delete(&action.id)?;
            }
        }
        Ok(())
    }

    fn write_transitions(
        &mut self,
        transitions: &[&Values],
        sections: &[BoardSection],
    ) -> Result<(), RepositoryError> {
        // Only an older format has them, from before a project had other boards.
        let Some(top) = sections.first().filter(|_| !transitions.is_empty()) else {
            return Ok(());
        };
        let lanes = self.swimlanes.list_for_board(&top.board_id)?;
        let actions = self.actions.list()?;
        for transition in transitions {
            let from = transition.get("from");
            let to_id = named(&lanes, transition.get("to")).map(|lane| lane.id.as_str());
            let from_id = match text(from) {
                Some("*") => Some("*"),
                _ => named(&lanes, from).map(|lane| lane.id.as_str()),
            };
            let (Some(to_id), Some(from_id)) = (to_id, from_id) else {
                let unknown = if to_id.is_none() {
                    transition.get("to")
                } else {
                    from
                };
                self.warnings.push(&text!(
                    "Transition references unknown column \"{columnName}\". Skipped.",
                    columnName = shown(unknown),
                ));
                continue;
            };
            let connection = self.context.connection;
            connection.execute(
                "DELETE FROM swimlane_transitions WHERE from_swimlane_id = ? AND to_swimlane_id = ?",
                [from_id, to_id],
            )?;
            for (order, name) in
                (0_i64..).zip(list(transition.get("actions")).into_iter().flatten())
            {
                let mut same_name = actions.iter().rev();
                let Some(action) =
                    same_name.find(|action| Some(action.name.as_str()) == name.as_str())
                else {
                    self.warnings.push(&text!(
                        "Transition references unknown action \"{actionName}\". Skipped.",
                        actionName = shown(Some(name)),
                    ));
                    continue;
                };
                connection.execute(
                    "INSERT INTO swimlane_transitions (id, from_swimlane_id, to_swimlane_id, action_id, execution_order) VALUES (?, ?, ?, ?, ?)",
                    (self.context.stamps.new_id(), from_id, to_id, &action.id, order),
                )?;
            }
        }
        Ok(())
    }

    /// A column names the one it moves to, and that is one of its own board.
    fn write_plan_exit_targets(
        &mut self,
        sections: &[BoardSection],
    ) -> Result<(), RepositoryError> {
        for section in sections {
            let lanes = self.swimlanes.list_for_board(&section.board_id)?;
            let columns = section.columns.iter();
            let columns =
                columns.filter_map(|column| Some((column, named(&lanes, column.get("name"))?)));
            for (column, lane) in columns {
                let target_name = column.get("planExitTarget");
                let target = named(&lanes, target_name.filter(|name| is_truthy(Some(name))));
                if is_truthy(target_name) {
                    if target.is_none() {
                        self.warnings.push(&text!(
                            "planExitTarget references unknown column \"{columnName}\". Cleared.",
                            columnName = shown(target_name),
                        ));
                    }
                } else if !self.is_reset(&lane.id, "planExitTarget") {
                    continue;
                }
                let changed = SwimlaneUpdateInput {
                    plan_exit_target_id: Some(target.map(|target| target.id.clone())),
                    ..SwimlaneUpdateInput::no_change(&lane.id)
                };
                self.swimlanes.update(changed)?;
            }
        }
        Ok(())
    }
}

fn position_of(index: usize) -> Number {
    Number::new(f64::from(u32::try_from(index).unwrap_or(u32::MAX)))
}

/// Adds a column with the file's values, and the default of each that the file leaves out, and answers its id. Its
/// automations and the column after its plan are not in it, because both can name a column that is not there yet.
///
/// `column` comes from [`stored_texts`].
pub(super) fn create_column(
    swimlanes: &SwimlaneRepository<'_>,
    board_id: &str,
    column: &Values,
    index: usize,
    first_message: FirstMessageFields,
) -> Result<String, RepositoryError> {
    let fields = ColumnFields {
        column,
        lane: None,
        resets: None,
    };
    let placement = SwimlanePlacement {
        id: text(column.get("id")).map(str::to_owned),
        is_ghost: Some(false),
        role: fields.role(),
        position: Some(position_of(index)),
    };
    let created = swimlanes.create(fields.create(board_id, first_message), placement)?;
    Ok(created.id)
}

/// Whether the column is To Do or Done. A copy of a board brings whatever the file says, so the key alone says nothing.
fn system_role(column: &Values) -> Option<SwimlaneRole> {
    SwimlaneRole::normalize(column.get("role")?)
}

/// The column with each of its texts as the database stores it.
pub(super) fn stored_texts(
    connection: &Connection,
    column: &Values,
    is_new: bool,
) -> Result<Values, RepositoryError> {
    let is_custom = system_role(column).is_none();
    let mut stored = column.clone();
    for (key, value) in &mut stored {
        let is_written = match key.as_str() {
            "id" => is_new,
            "description" | "color" | "icon" => true,
            // To Do and Done have none of these, whatever the file says.
            "permissionMode"
            | "agentOverride"
            | "modelOverride"
            | "effortOverride"
            | "sessionTarget"
            | "sessionSpawnStrategy" => is_custom,
            _ => false,
        };
        if !is_written {
            continue;
        }
        // A new column takes its default for a color or an icon that is nothing to JavaScript.
        *value = if is_new && matches!(key.as_str(), "color" | "icon") && !is_truthy(Some(value)) {
            if value.is_null() {
                Value::Null
            } else {
                "".into()
            }
        } else {
            stored_text(connection, value)?.into()
        };
    }
    Ok(stored)
}

/// `SQLite`'s own error for the row that the original tries to write.
fn missing(column: &str) -> RepositoryError {
    let code = ffi::Error::new(ffi::SQLITE_CONSTRAINT_NOTNULL);
    let message = format!("NOT NULL constraint failed: actions.{column}");
    rusqlite::Error::SqliteFailure(code, Some(message)).into()
}

/// What a column of texts holds after the original bound this value to it. None is a null.
fn stored_text(connection: &Connection, value: &Value) -> Result<Option<String>, RepositoryError> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        // Every number is a double there, so 5 is stored as `5.0`. The database has a way of its own to write one.
        Value::Number(number) => {
            let sql = "SELECT CAST(CAST(? AS REAL) AS TEXT)";
            Ok(connection.query_row(sql, [number.as_f64()], |row| row.get(0))?)
        }
        _ => Err(RepositoryError::Failed(
            "SQLite3 can only bind numbers, strings, bigints, buffers, and null".to_owned(),
        )),
    }
}

/// The column with this name. The last one, if there are two.
fn named<'lanes>(lanes: &'lanes [Swimlane], name: Option<&Value>) -> Option<&'lanes Swimlane> {
    let name = text(name)?;
    lanes.iter().rev().find(|lane| lane.name == name)
}

/// The column's first message, and why its Condition could not be read. One that cannot be read leaves the one the
/// column has, and the message off when it was off. A new column has none to hold its message back, so it starts with
/// the message off.
pub(super) fn read_first_message(
    column: &Values,
    lane: Option<&Swimlane>,
    priority_levels: &[PriorityLevel],
) -> (FirstMessageFields, Option<FirstMessageConditionProblem>) {
    if system_role(column).is_some() {
        return (FirstMessageFields::default(), None);
    }
    let automations = column.get("automations");
    let read =
        read_first_message_config(automations, priority_levels, DEFAULT_SPAWN_PROMPT_TEMPLATE);
    if read.condition_problem.is_none() {
        return (read.fields, None);
    }
    let current = lane.map(FirstMessageFields::from).unwrap_or_default();
    let fields = FirstMessageFields {
        first_message_enabled: read.fields.first_message_enabled
            && lane.is_some_and(|lane| lane.first_message_enabled),
        first_message: read.fields.first_message,
        ..current
    };
    (fields, read.condition_problem)
}

fn first_message_warning(column_name: Shown, problem: FirstMessageConditionProblem) -> Text {
    match problem {
        FirstMessageConditionProblem::FilterShape => text!(
            "In \"{columnName}\", its first message has a filter that is not {shape}. Kept the column's current first message Condition.",
            columnName = column_name,
            shape = BOARD_FILTER_SHAPE,
        ),
        FirstMessageConditionProblem::UnknownPriorities { priorities } => text!(
            "In \"{columnName}\", its first message has a filter priority {priorities} that is not one of this project's priority levels. Kept the column's current first message Condition.",
            columnName = column_name,
            priorities = quoted(priorities.iter()),
        ),
        FirstMessageConditionProblem::ConditionNotText => text!(
            "In \"{columnName}\", its first message has a condition that is not text. Kept the column's current first message Condition.",
            columnName = column_name,
        ),
    }
}

/// What a column's fields become: the file's value, or else what the column has. A new column, and a field that
/// is reset, have the default in its place.
struct ColumnFields<'a> {
    column: &'a Values,
    lane: Option<&'a Swimlane>,
    resets: Option<&'a HashSet<String>>,
}

impl ColumnFields<'_> {
    fn role(&self) -> Option<SwimlaneRole> {
        system_role(self.column)
    }

    fn kept(&self, key: &str) -> Option<&Swimlane> {
        self.lane
            .filter(|_| !self.resets.is_some_and(|resets| resets.contains(key)))
    }

    fn text(&self, key: &str, current: impl Fn(&Swimlane) -> Option<String>) -> Option<String> {
        if let Some(value) = text(self.column.get(key)) {
            return Some(value.to_owned());
        }
        match self.kept(key) {
            Some(lane) => current(lane),
            None => text(column_field_default(key).as_ref()).map(str::to_owned),
        }
    }

    fn flag(&self, key: &str, current: impl Fn(&Swimlane) -> bool) -> bool {
        let value = self.column.get(key);
        if !is_nothing(value) {
            return is_truthy(value);
        }
        self.kept(key)
            .map_or_else(|| is_truthy(column_field_default(key).as_ref()), current)
    }

    fn description(&self) -> Option<String> {
        self.text("description", |lane| lane.description.clone())
    }

    fn color(&self) -> Option<String> {
        self.text("color", |lane| Some(lane.color.clone()))
    }

    fn icon(&self) -> Option<String> {
        self.text("icon", |lane| lane.icon.clone())
    }

    fn is_archived(&self) -> bool {
        match self.role() {
            Some(role) => role == SwimlaneRole::Done,
            None => self.flag("archived", |lane| lane.is_archived),
        }
    }

    /// The value of a field that To Do and Done do not have.
    fn custom(&self, key: &str, current: impl Fn(&Swimlane) -> Option<String>) -> Option<String> {
        self.role()
            .is_none()
            .then(|| self.text(key, current))
            .flatten()
    }

    fn permission_mode(&self) -> Option<OrUnknown<PermissionMode>> {
        let current = |lane: &Swimlane| {
            lane.permission_mode
                .as_ref()
                .map(|mode| mode.as_str().to_owned())
        };
        self.custom("permissionMode", current)
            .map(|mode| OrUnknown::from_text(&mode))
    }

    fn auto_spawn(&self) -> bool {
        self.role().is_none() && self.flag("autoSpawn", |lane| lane.auto_spawn)
    }

    fn agent_override(&self) -> Option<String> {
        self.custom("agentOverride", |lane| lane.agent_override.clone())
    }

    fn model_override(&self) -> Option<String> {
        self.custom("modelOverride", |lane| lane.model_override.clone())
    }

    fn effort_override(&self) -> Option<String> {
        self.custom("effortOverride", |lane| lane.effort_override.clone())
    }

    fn handoff_context(&self) -> bool {
        self.flag("handoffContext", |lane| lane.handoff_context)
    }

    fn session_target(&self) -> OrUnknown<SessionTarget> {
        let current = |lane: &Swimlane| Some(lane.session_target.as_str().to_owned());
        self.custom("sessionTarget", current)
            .map_or(SessionTarget::Main.into(), |target| {
                OrUnknown::from_text(&target)
            })
    }

    fn session_spawn_strategy(&self) -> OrUnknown<SessionSpawnStrategy> {
        let current = |lane: &Swimlane| Some(lane.session_spawn_strategy.as_str().to_owned());
        self.custom("sessionSpawnStrategy", current)
            .map_or(SessionSpawnStrategy::CreateOrResume.into(), |strategy| {
                OrUnknown::from_text(&strategy)
            })
    }

    /// A column whose file does not say `automatic` asks the user, whatever it did before.
    fn plan_approval(&self) -> OrUnknown<PlanApproval> {
        let is_automatic =
            text(self.column.get("planApproval")) == Some(PlanApproval::Automatic.as_str());
        if is_automatic && self.role().is_none() {
            PlanApproval::Automatic.into()
        } else {
            PlanApproval::Manual.into()
        }
    }

    /// A column whose file gives no number has no limit, whatever it had before.
    fn max_agents(&self) -> Option<Number> {
        let max_agents = self.column.get("maxAgents")?.as_f64()?;
        (max_agents >= 1.0 && self.role().is_none()).then(|| Number::new(max_agents.floor()))
    }

    fn name(&self) -> String {
        text(self.column.get("name")).unwrap_or_default().to_owned()
    }

    fn update(
        &self,
        id: &str,
        position: Number,
        first_message: FirstMessageFields,
    ) -> SwimlaneUpdateInput {
        SwimlaneUpdateInput {
            name: Some(self.name()),
            description: Some(self.description()),
            color: self.color(),
            icon: Some(self.icon()),
            position: Some(position),
            is_archived: Some(self.is_archived()),
            is_ghost: Some(false),
            permission_mode: Some(self.permission_mode()),
            auto_spawn: Some(self.auto_spawn()),
            agent_override: Some(self.agent_override()),
            model_override: Some(self.model_override()),
            effort_override: Some(self.effort_override()),
            handoff_context: Some(self.handoff_context()),
            session_target: Some(self.session_target()),
            session_spawn_strategy: Some(self.session_spawn_strategy()),
            plan_approval: Some(self.plan_approval()),
            max_agents: Some(self.max_agents()),
            first_message_enabled: Some(first_message.first_message_enabled),
            first_message: Some(first_message.first_message),
            first_message_filter: Some(first_message.first_message_filter),
            first_message_condition: Some(first_message.first_message_condition),
            ..SwimlaneUpdateInput::no_change(id)
        }
    }

    fn create(&self, board_id: &str, first_message: FirstMessageFields) -> SwimlaneCreateInput {
        SwimlaneCreateInput {
            board_id: Some(board_id.to_owned()),
            name: self.name(),
            description: Some(self.description()),
            color: self.color(),
            icon: Some(self.icon()),
            permission_mode: Some(self.permission_mode()),
            auto_spawn: Some(self.auto_spawn()),
            auto_command: Some(None),
            auto_command_mode: Some(AutoCommandMode::Immediate.into()),
            first_message_enabled: Some(first_message.first_message_enabled),
            first_message: Some(first_message.first_message),
            first_message_filter: Some(first_message.first_message_filter),
            first_message_condition: Some(first_message.first_message_condition),
            plan_exit_target_id: None,
            plan_approval: Some(self.plan_approval()),
            agent_override: Some(self.agent_override()),
            model_override: Some(self.model_override()),
            effort_override: Some(self.effort_override()),
            handoff_context: Some(self.handoff_context()),
            session_target: Some(self.session_target()),
            session_spawn_strategy: Some(self.session_spawn_strategy()),
            max_agents: Some(self.max_agents()),
            is_archived: Some(self.is_archived()),
        }
    }
}
