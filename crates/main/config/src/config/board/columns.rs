//! The board's file, made from the database (`build-config.ts` and `column-field-defaults.ts`).

use std::collections::HashMap;

use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AutomationRepository, BoardRepository, FailureLog, RepositoryError, SwimlaneRepository,
};
use kangentic_shared_content::automations::filter::task_filter_to_board;
use kangentic_shared_content::automations::final_line_match::board_condition_of;
use kangentic_shared_content::automations::first_message::{
    FirstMessageFields, serialize_first_message,
};
use kangentic_shared_content::automations::manifest::{
    AUTOMATION_TRIGGERS, automation_manifest, automation_trigger_file_key, is_retired_action_type,
};
use kangentic_shared_domain::js::in_property_order;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutomationTrigger, AutomationType, ColumnAutomation, ProjectBoard, Swimlane,
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};

use super::automations::{fits_config, is_understood_row_key};
use super::file::MODIFIED_BY;
use super::format::{FIRST_MESSAGE_KEY, file_format_version_for, trigger_keys};
use super::json::{is_nothing, is_truthy, list, object, text};
use super::priorities::PriorityLevel;
use super::sections::{BoardExportPlan, file_columns_of, plan_board_export};
use crate::config::Values;

/// What a key that is not in the file stands for (`COLUMN_FIELD_DEFAULTS`). None for a key that has no default.
pub(super) fn column_field_default(key: &str) -> Option<Value> {
    Some(match key {
        "description" | "icon" | "permissionMode" | "agentOverride" | "modelOverride"
        | "effortOverride" => Value::Null,
        "color" => "#3b82f6".into(),
        "archived" | "handoffContext" => false.into(),
        "autoSpawn" => true.into(),
        "sessionTarget" => "main".into(),
        "sessionSpawnStrategy" => "create_or_resume".into(),
        _ => return None,
    })
}

/// To Do and Done have one fixed value for each of these, whatever the file says.
const ROLE_PINNED_FIELDS: [&str; 10] = [
    "permissionMode",
    "autoSpawn",
    "agentOverride",
    "modelOverride",
    "effortOverride",
    "sessionTarget",
    "sessionSpawnStrategy",
    "planApproval",
    "maxAgents",
    "archived",
];

pub(super) fn json_of(value: &impl Serialize) -> Value {
    // No type of the app fails: none has a map whose keys are not texts.
    serde_json::to_value(value).unwrap_or_default()
}

/// All boards of a project's database.
pub(super) struct StoredBoards {
    pub boards: Vec<ProjectBoard>,
    home: ProjectBoard,
    /// Whether a board has a change that never reached a file.
    pub needs_write: bool,
    /// The columns of every board, and the ghosts among them.
    pub lanes: Vec<Swimlane>,
    automations: HashMap<String, Vec<ColumnAutomation>>,
    priority_levels: Vec<PriorityLevel>,
}

impl StoredBoards {
    pub fn read(
        connection: &Connection,
        stamps: &dyn Stamps,
        log: &dyn FailureLog,
        priority_levels: Vec<PriorityLevel>,
    ) -> Result<Self, RepositoryError> {
        let repository = BoardRepository::new(connection, stamps);
        let lanes = SwimlaneRepository::new(connection, stamps).list_all()?;
        let mut automations: HashMap<String, Vec<ColumnAutomation>> = HashMap::new();
        for automation in AutomationRepository::new(connection, stamps, log).list_all()? {
            automations
                .entry(automation.swimlane_id.clone())
                .or_default()
                .push(automation);
        }
        Ok(Self {
            boards: repository.list()?,
            home: repository.home()?,
            needs_write: !repository.ids_needing_write()?.is_empty(),
            lanes,
            automations,
            priority_levels,
        })
    }

    pub const fn home(&self) -> &ProjectBoard {
        &self.home
    }

    pub fn board(&self, id: &str) -> BoardLanes<'_> {
        let lanes = self.lanes.iter();
        BoardLanes {
            lanes: lanes
                .filter(|lane| lane.board_id == id && !lane.is_ghost)
                .collect(),
            automations: &self.automations,
            priority_levels: &self.priority_levels,
        }
    }

    /// The whole of the team's file, for a project with no local columns (`buildBoardConfigFromDb`).
    pub fn team_config(&self, existing: Option<&Values>, fingerprint: &str) -> Values {
        let plan = plan_board_export(self, existing);
        export_boards(
            &plan,
            existing,
            fingerprint,
            |board, existing_columns, _| self.board(&board.id).team_columns(existing_columns),
        )
    }
}

/// The columns of one board, as the file has them.
pub(super) struct BoardLanes<'a> {
    /// The columns the board shows, in their order.
    pub lanes: Vec<&'a Swimlane>,
    automations: &'a HashMap<String, Vec<ColumnAutomation>>,
    priority_levels: &'a [PriorityLevel],
}

impl<'a> BoardLanes<'a> {
    pub fn lane(&self, id: &str) -> Option<&'a Swimlane> {
        self.lanes.iter().copied().find(|lane| lane.id == id)
    }

    fn automations_of(&self, lane: &Swimlane) -> &'a [ColumnAutomation] {
        self.automations.get(&lane.id).map_or(&[], Vec::as_slice)
    }

    pub fn first_message_of(&self, lane: &Swimlane) -> Option<Value> {
        let fields = FirstMessageFields::from(lane);
        serialize_first_message(
            lane.role.as_ref(),
            &fields,
            self.priority_levels,
            DEFAULT_SPAWN_PROMPT_TEMPLATE,
        )
        .map(|config| json_of(&config))
    }

    fn team_columns(&self, existing: Option<&Vec<Value>>) -> Vec<Value> {
        let existing = existing.into_iter().flatten();
        let existing: Vec<&Values> = existing.filter_map(Value::as_object).collect();
        let columns = self.lanes.iter().map(|lane| {
            let existing_column = find_existing_column(&existing, lane);
            let name_of = |id: &str| self.lane(id).map(|lane| lane.name.clone());
            self.column(lane, existing_column, name_of).into()
        });
        columns.collect()
    }

    /// One column of the file. A value that is the default is left out (`serializeColumn`).
    pub fn column(
        &self,
        lane: &Swimlane,
        existing: Option<&Values>,
        name_of: impl Fn(&str) -> Option<String>,
    ) -> Values {
        let has_role = is_system(lane);
        let mut column = Values::new();
        let mut set = |key: &str, is_written: bool, value: Value| {
            if is_written {
                column.insert(key.to_owned(), value);
            }
        };
        let filled = |value: Option<&str>| value.is_some_and(|value| !value.is_empty());
        let differs = |key: &str, value: &Value| column_field_default(key).as_ref() != Some(value);

        set("id", true, json_of(&lane.id));
        set("name", true, json_of(&lane.name));
        set("role", has_role, json_of(&lane.role));
        set(
            "description",
            filled(lane.description.as_deref()),
            json_of(&lane.description),
        );
        set("icon", filled(lane.icon.as_deref()), json_of(&lane.icon));
        let color = json_of(&lane.color);
        set(
            "color",
            filled(Some(&lane.color)) && differs("color", &color),
            color,
        );
        set(
            "autoSpawn",
            lane.auto_spawn || !has_role,
            lane.auto_spawn.into(),
        );
        let permission_mode = json_of(&lane.permission_mode);
        set(
            "permissionMode",
            is_truthy(Some(&permission_mode)),
            permission_mode,
        );
        let is_done = lane
            .role
            .as_ref()
            .is_some_and(|role| role.as_str() == "done");
        set("archived", lane.is_archived && !is_done, true.into());
        for (key, value) in [
            ("agentOverride", &lane.agent_override),
            ("modelOverride", &lane.model_override),
            ("effortOverride", &lane.effort_override),
        ] {
            set(key, filled(value.as_deref()), json_of(value));
        }
        set("handoffContext", lane.handoff_context, true.into());
        for (key, value) in [
            ("sessionTarget", json_of(&lane.session_target)),
            (
                "sessionSpawnStrategy",
                json_of(&lane.session_spawn_strategy),
            ),
        ] {
            set(key, differs(key, &value), value);
        }
        let plan_approval = json_of(&lane.plan_approval);
        set(
            "planApproval",
            plan_approval != "manual" && !has_role,
            plan_approval,
        );
        set(
            "maxAgents",
            lane.max_agents.is_some() && !has_role,
            json_of(&lane.max_agents),
        );
        let automations = self.serialize_automations(lane, existing_automations(existing));
        set("automations", automations.is_some(), json_of(&automations));
        let target = lane
            .plan_exit_target_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .and_then(name_of);
        set(
            "planExitTarget",
            filled(target.as_deref()),
            json_of(&target),
        );
        column
    }

    /// A column's automations, or None when it has none.
    ///
    /// What this build does not know in the file's own is kept: a group, a row of an unknown type, and a key of a
    /// row.
    pub fn serialize_automations(
        &self,
        lane: &Swimlane,
        existing: Option<&Values>,
    ) -> Option<Values> {
        let mut result = Values::new();
        if let Some(first_message) = self.first_message_of(lane) {
            result.insert(FIRST_MESSAGE_KEY.to_owned(), first_message);
        }
        for trigger in AUTOMATION_TRIGGERS.iter().copied() {
            let key = automation_trigger_file_key(trigger);
            let existing_group = existing
                .and_then(|existing| list(existing.get(key)))
                .map_or(&[] as &[Value], Vec::as_slice);
            let mut group = self.serialize_group(lane, trigger, existing_group);
            carry_unknown_rows(&mut group, existing_group);
            if !group.is_empty() {
                let group: Vec<Value> = group.into_iter().map(Value::Object).collect();
                result.insert(key.to_owned(), group.into());
            }
        }
        for (key, value) in existing.into_iter().flat_map(in_property_order) {
            if key != FIRST_MESSAGE_KEY && !trigger_keys().any(|known| known == key) {
                result.insert(key.clone(), value.clone());
            }
        }
        (!result.is_empty()).then_some(result)
    }

    fn serialize_group(
        &self,
        lane: &Swimlane,
        trigger: AutomationTrigger,
        existing_group: &[Value],
    ) -> Vec<Values> {
        let mut automations: Vec<&ColumnAutomation> = self
            .automations_of(lane)
            .iter()
            .filter(|automation| automation.trigger.known() == Some(trigger))
            .collect();
        automations.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
        automations
            .into_iter()
            .map(|automation| self.serialize_row(automation, existing_group))
            .collect()
    }

    fn serialize_row(&self, automation: &ColumnAutomation, existing_group: &[Value]) -> Values {
        let mut row = Values::new();
        let mut set = |key: &str, value: Value| row.insert(key.to_owned(), value);
        set("name", json_of(&automation.name));
        set("type", json_of(&automation.r#type));
        if !automation.enabled {
            set("enabled", false.into());
        }
        if let Some(filter) = task_filter_to_board(automation.filter.as_ref(), self.priority_levels)
        {
            set("filter", json_of(&filter));
        }
        let condition = board_condition_of(
            automation.final_line.as_deref(),
            Some(&automation.text_match_source),
            automation.condition.as_deref(),
        );
        if let Some(condition) = condition {
            set("condition", json_of(&condition));
        }
        if let Some(max_runs) = automation.max_runs {
            set("maxRuns", json_of(&max_runs));
        }
        let existing_row = existing_group
            .iter()
            .filter_map(Value::as_object)
            .find(|row| {
                text(row.get("name")) == Some(&automation.name)
                    && text(row.get("type")) == Some(automation.r#type.as_str())
            });
        let automation_type = automation.r#type.known();
        let config = json_of(&automation.config);
        let fields = automation_type.map_or(&[] as &[_], |known| automation_manifest(known).fields);
        for field in fields {
            let is_empty = |value: &Value| match value {
                Value::Null => true,
                Value::String(text) => text.is_empty(),
                Value::Array(items) => items.is_empty(),
                Value::Object(members) => members.is_empty(),
                Value::Bool(_) | Value::Number(_) => false,
            };
            // The database has no field of the wrong type, so the file's own is kept, or the write would lose it.
            let misfit = || {
                let value = existing_row?.get(field.key)?;
                (!fits_config(field.key, value)).then_some(value)
            };
            let value = config.get(field.key).or_else(misfit);
            if let Some(value) = value.filter(|value| !is_empty(value)) {
                set(field.key, value.clone());
            }
        }
        for (key, value) in existing_row.into_iter().flat_map(in_property_order) {
            if !is_understood_row_key(automation_type, key) && !row.contains_key(key) {
                row.insert(key.clone(), value.clone());
            }
        }
        row
    }
}

/// Puts back each row of the file whose type this build does not know, after the row that was before it.
fn carry_unknown_rows(group: &mut Vec<Values>, existing_group: &[Value]) {
    let mut anchor: Option<&str> = None;
    for candidate in existing_group.iter().filter_map(Value::as_object) {
        let Some(name) = text(candidate.get("name")).filter(|name| !name.is_empty()) else {
            continue;
        };
        let named = |name: &str| {
            let is_named = |row: &Values| text(row.get("name")) == Some(name);
            group.iter().position(is_named)
        };
        let row_type = text(candidate.get("type")).unwrap_or_default();
        let is_known = row_type.parse::<AutomationType>().is_ok()
            || row_type == "send_command"
            || is_retired_action_type(row_type);
        if !is_known {
            let place = anchor.and_then(named).map_or(0, |index| index + 1);
            group.insert(place, candidate.clone());
            anchor = Some(name);
        } else if named(name).is_some() {
            anchor = Some(name);
        }
    }
}

/// Whether a column is To Do or Done.
pub(super) fn is_system(lane: &Swimlane) -> bool {
    lane.role
        .as_ref()
        .is_some_and(|role| role.known().is_some())
}

/// The file's entry of a column: by id, or else by name.
pub(super) fn find_existing_column<'columns>(
    columns: &[&'columns Values],
    lane: &Swimlane,
) -> Option<&'columns Values> {
    let find = |key: &str, wanted: &str| {
        let mut columns = columns.iter().copied();
        columns.find(|column| text(column.get(key)) == Some(wanted))
    };
    find("id", &lane.id).or_else(|| find("name", &lane.name))
}

pub(super) fn existing_automations(column: Option<&Values>) -> Option<&Values> {
    object(column?.get("automations"))
}

/// The value a key of a local entry has in the database (`readColumnFieldValue`).
pub(super) enum FieldRead {
    /// The database has no such value, or a fixed one.
    Unknown,
    /// The column has none, and its key goes.
    Missing,
    Value(Value),
}

pub(super) fn read_column_field(
    lane: &Swimlane,
    key: &str,
    name_of: impl Fn(&str) -> Option<String>,
) -> FieldRead {
    if is_system(lane) && ROLE_PINNED_FIELDS.contains(&key) {
        return FieldRead::Unknown;
    }
    FieldRead::Value(match key {
        "name" => json_of(&lane.name),
        "description" => json_of(&lane.description.as_deref().filter(|text| !text.is_empty())),
        "role" => match &lane.role {
            None => return FieldRead::Missing,
            role => json_of(role),
        },
        "icon" => json_of(&lane.icon),
        "color" => json_of(&lane.color),
        "autoSpawn" => lane.auto_spawn.into(),
        "permissionMode" => json_of(&lane.permission_mode),
        "planExitTarget" => json_of(&lane.plan_exit_target_id.as_deref().and_then(name_of)),
        "planApproval" => json_of(&lane.plan_approval),
        "maxAgents" => json_of(&lane.max_agents),
        "archived" => lane.is_archived.into(),
        "agentOverride" => json_of(&lane.agent_override),
        "modelOverride" => json_of(&lane.model_override),
        "effortOverride" => json_of(&lane.effort_override),
        "handoffContext" => lane.handoff_context.into(),
        "sessionTarget" => json_of(&lane.session_target),
        "sessionSpawnStrategy" => json_of(&lane.session_spawn_strategy),
        _ => return FieldRead::Unknown,
    })
}

/// The team's file, with the columns of each board that it lists. `columns_of` makes them from a board, the columns
/// that the file has for it now, and whether it is the one at the top.
pub(super) fn export_boards(
    plan: &BoardExportPlan<'_>,
    existing: Option<&Values>,
    fingerprint: &str,
    mut columns_of: impl FnMut(&ProjectBoard, Option<&Vec<Value>>, bool) -> Vec<Value>,
) -> Values {
    let columns = columns_of(plan.top, file_columns_of(existing, plan.top, true), true);
    let boards = plan.others.as_ref().map(|others| {
        let mut top = Values::from_iter([
            ("id".to_owned(), plan.top.id.as_str().into()),
            ("name".to_owned(), board_name_of(plan.top).into()),
        ]);
        if plan.top_position > 0 {
            top.insert("position".to_owned(), plan.top_position.into());
        }
        let others = others.iter().copied().map(|board| {
            let columns = columns_of(board, file_columns_of(existing, board, false), false);
            json!({ "id": board.id, "name": board_name_of(board), "columns": columns })
        });
        (top, others.collect())
    });
    assemble_board_config(columns, boards, existing, fingerprint)
}

/// The whole file: these columns, and what else the file has that the board does not (`assembleBoardConfig`).
/// `boards` has what the file says of the home board, and the other boards.
///
/// The original writes a fixed list of keys, so any other key at the top of the file is lost. So is one of a
/// column that this build does not know.
fn assemble_board_config(
    columns: Vec<Value>,
    boards: Option<(Values, Vec<Value>)>,
    existing: Option<&Values>,
    fingerprint: &str,
) -> Values {
    let of = |key: &str| existing.and_then(|existing| existing.get(key));
    let mut config = Values::new();
    let (board, boards) = boards
        .map(|(board, boards)| (Value::Object(board), Value::Array(boards)))
        .unzip();
    let version = file_format_version_for(&columns, of("prompts"), of("serve"), boards.as_ref());
    config.insert("version".to_owned(), version.into());
    for (key, value) in [
        ("board", board),
        ("columns", Some(columns.into())),
        ("boards", boards),
    ] {
        if let Some(value) = value {
            config.insert(key.to_owned(), value);
        }
    }
    let filled_list = |key: &str| list(of(key)).filter(|entries| !entries.is_empty());
    if let Some(shortcuts) = filled_list("shortcuts") {
        let mut shortcuts = shortcuts.clone();
        for shortcut in shortcuts.iter_mut().filter_map(Value::as_object_mut) {
            // Older builds had it say where a shortcut shows.
            shortcut.shift_remove("display");
        }
        config.insert("shortcuts".to_owned(), shortcuts.into());
    }
    if let Some(prompts) = filled_list("prompts") {
        config.insert("prompts".to_owned(), prompts.clone().into());
    }
    // The original asks for a length, which a text has too, and so can an object that somebody wrote by hand.
    let profiles = of("profiles").filter(|profiles| match profiles {
        Value::Array(profiles) => !profiles.is_empty(),
        Value::String(profiles) => !profiles.is_empty(),
        Value::Object(profiles) => match profiles.get("length") {
            Some(Value::Number(length)) => length.as_f64().is_some_and(|length| length > 0.0),
            // JavaScript compares a text as the number in it.
            Some(Value::String(length)) => length
                .trim()
                .parse::<f64>()
                .is_ok_and(|length| length > 0.0),
            _ => false,
        },
        _ => false,
    });
    let branch_and_script = ["defaultBaseBranch", "stopScript"]
        .map(|key| (key, of(key).filter(|value| is_truthy(Some(value)))));
    let serve = of("serve").filter(|serve| !is_nothing(Some(serve)));
    for (key, value) in [("profiles", profiles)]
        .into_iter()
        .chain(branch_and_script)
        .chain([("serve", serve)])
    {
        if let Some(value) = value {
            config.insert(key.to_owned(), value.clone());
        }
    }
    config.insert(MODIFIED_BY.to_owned(), fingerprint.into());
    config
}
