//! The commands that change the columns of a board: `column-commands.ts`.

pub(super) mod column_detail;
pub(super) mod column_enums;
pub(super) mod column_resolver;
pub(super) mod column_task_order;
pub(super) mod profiles;

use kangentic_automations::runner::row_guards;
use kangentic_automations::{
    ColumnMessageWriteAction, set_column_message, set_column_message_mode,
};
use kangentic_config::config::PriorityLevel;
use kangentic_database::write_transaction;
use kangentic_db_repositories::SwimlanePlacement;
use kangentic_shared_content::automations::filter::{
    task_filter_from_board, task_filter_read_problem, task_filter_to_board,
};
use kangentic_shared_content::automations::final_line_match::AGENT_CONDITION_MAX_LENGTH;
use kangentic_shared_content::automations::first_message::{
    normalize_first_message, normalize_first_message_condition,
};
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_domain::sessions::snap_spawn_strategy_to_target;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutoCommandMode, AutomationTaskFilter, ColumnAutomation, Number, OrUnknown,
    SessionSpawnStrategy, SessionTarget, StringEnum, Swimlane, SwimlaneCreateInput, SwimlaneRole,
    SwimlaneUpdateInput, Task,
};
use kangentic_transition_engine::spawn::column_strategy::{RowGuards, resolve_column_message};
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::board::backlog::cut_text;
use crate::board_resolver::board_to_change;
use crate::columns::column_enums::{enum_words, parse_enum_param};
use crate::columns::column_resolver::{ANY_COLUMN, has_role, list_active_swimlanes, role_of};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{cut, is_truthy, number_of, to_text};
use crate::params::Params;
use crate::response::CommandResponse;

const NAME_MAX: usize = 100;
const DESCRIPTION_MAX: usize = 1000;
const MESSAGE_MAX: usize = 4000;
const MODEL_MAX: usize = 200;
const EFFORT_MAX: usize = 50;

/// `boardFileNote`: what an agent hears when the change is not in the board's file.
pub(crate) fn board_file_note(not_saved_reason: Option<&str>) -> String {
    match not_saved_reason {
        Some(reason) if !reason.is_empty() => {
            format!(" The change is on the board but was not saved to kangentic.json: {reason}")
        }
        _ => String::new(),
    }
}

/// A setting that `null` clears. `None` when it is not given.
fn clearable(params: Params<'_>, name: &str, units: usize) -> Option<Option<String>> {
    let value = params.given(name)?;
    Some((!value.is_null()).then(|| cut_text(Some(value), units)))
}

/// A setting that takes one of a few words.
fn word<T: StringEnum>(params: Params<'_>, name: &str) -> Result<Option<OrUnknown<T>>> {
    let Some(value) = params.value(name) else {
        return Ok(None);
    };
    let word = parse_enum_param(Some(value), enum_words(name).unwrap_or_default(), name)?;
    Ok(Some(OrUnknown::from_text(word)))
}

/// `parseMaxAgents`. `None` when it is not given.
fn max_agents_param(params: Params<'_>) -> Result<Option<Option<Number>>> {
    match params.given("maxAgents") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => match value.as_f64() {
            Some(count) if count.fract() == 0.0 && count >= 1.0 => {
                Ok(Some(Some(Number::new(count))))
            }
            _ => decline("maxAgents must be a whole number of at least 1, or null for no limit."),
        },
    }
}

/// The column of this board that `planExitTargetColumn` names.
fn plan_exit_target(
    target: &Value,
    board_id: &str,
    context: &CommandContext,
    database: &Connection,
) -> Result<String> {
    let name = to_text(Some(target));
    match context.column(database, board_id, Some(&name), ANY_COLUMN) {
        Ok(found) => Ok(found.swimlane.id),
        Err(CommandError::Declined(error)) => decline(format!("planExitTargetColumn: {error}")),
        Err(other) => Err(other),
    }
}

/// The strategy that goes with a new target, when the column has another target now. One that a newer version wrote
/// stays.
fn snapped_strategy(column: &Swimlane, next: SessionTarget) -> Option<SessionSpawnStrategy> {
    let current = column.session_spawn_strategy.known()?;
    if column.session_target == next {
        return None;
    }
    let previous = match next {
        SessionTarget::Main => SessionTarget::Isolated,
        SessionTarget::Isolated => SessionTarget::Main,
    };
    let snapped = snap_spawn_strategy_to_target(previous, next, current);
    (snapped != current).then_some(snapped)
}

/// What the arguments say about a column's first message. `None` for each part that is not given.
#[derive(Default)]
struct FirstMessageParams {
    enabled: Option<bool>,
    message: Option<Option<String>>,
    filter: Option<Option<AutomationTaskFilter>>,
    condition: Option<Option<String>>,
}

impl FirstMessageParams {
    /// `parseFirstMessageParams`
    fn read(
        params: Params<'_>,
        role: Option<SwimlaneRole>,
        levels: &[PriorityLevel],
    ) -> Result<Self> {
        let [enabled, message, filter, condition] = [
            "firstMessageEnabled",
            "firstMessage",
            "firstMessageFilter",
            "firstMessageCondition",
        ]
        .map(|name| params.given(name));
        let touched = [enabled, message, filter, condition]
            .iter()
            .any(Option::is_some);
        if touched && role.is_some() {
            return decline("To Do and Done start no agent, so they have no first message.");
        }
        let mut read = Self::default();
        if let Some(value) = enabled {
            let Some(value) = value.as_bool() else {
                return decline("firstMessageEnabled must be true or false.");
            };
            read.enabled = Some(value);
        }
        read.message = match message {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(text)) => {
                let text = cut(text, MESSAGE_MAX);
                let message = normalize_first_message(Some(&text), DEFAULT_SPAWN_PROMPT_TEMPLATE);
                Some(message.map(str::to_owned))
            }
            Some(_) => return decline("firstMessage must be text, or null for the default."),
        };
        if filter.is_some() {
            let filter = task_filter_from_board(filter, levels);
            if let Some(problem) = task_filter_read_problem(&filter, levels, "firstMessageFilter") {
                return decline(format!("{problem} Nothing was saved."));
            }
            read.filter = Some(filter.filter);
        }
        read.condition = match condition {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(text)) if length(trim(text)) > AGENT_CONDITION_MAX_LENGTH => {
                return decline(format!(
                    "firstMessageCondition is longer than {AGENT_CONDITION_MAX_LENGTH} characters; shorten the sentence."
                ));
            }
            Some(Value::String(text)) => {
                Some(normalize_first_message_condition(Some(text)).map(str::to_owned))
            }
            Some(_) => return decline("firstMessageCondition must be text, or null for none."),
        };
        Ok(read)
    }

    fn changed(&self) -> impl Iterator<Item = &'static str> {
        [
            (self.enabled.is_some(), "firstMessageEnabled"),
            (self.message.is_some(), "firstMessage"),
            (self.filter.is_some(), "firstMessageFilter"),
            (self.condition.is_some(), "firstMessageCondition"),
        ]
        .into_iter()
        .filter_map(|(is_given, name)| is_given.then_some(name))
    }
}

struct Guards;

impl RowGuards for Guards {
    fn has_guard(&self, row: &ColumnAutomation) -> bool {
        row_guards::has_guard(row)
    }

    fn has_guard_besides_task_lines(&self, row: &ColumnAutomation) -> bool {
        row_guards::has_guard_besides_task_lines(row)
    }

    fn row_matches_task_filter(&self, row: &ColumnAutomation, task: &Task) -> bool {
        row_guards::row_matches_task_filter(row, task)
    }
}

/// `resolveColumnMessage(rows)?.message`: what the column tells an agent that arrives.
pub(crate) fn message_of(rows: &[ColumnAutomation]) -> Option<String> {
    resolve_column_message(rows, None, &Guards).map(|message| message.message)
}

/// The column as an answer has it.
fn shown(
    column: &Swimlane,
    levels: &[PriorityLevel],
    context: &CommandContext,
) -> Result<Map<String, Value>> {
    let database = context.database()?;
    let rows = context.automations(&database).list_for_column(&column.id)?;
    let message = message_of(&rows);
    let members = [
        ("id", json!(column.id)),
        ("name", json!(column.name)),
        ("description", json!(column.description)),
        ("color", json!(column.color)),
        ("icon", json!(column.icon)),
        ("role", json!(column.role)),
        ("autoSpawn", json!(column.auto_spawn)),
        ("autoCommand", json!(message)),
        ("agentOverride", json!(column.agent_override)),
        ("modelOverride", json!(column.model_override)),
        ("effortOverride", json!(column.effort_override)),
        ("permissionMode", json!(column.permission_mode)),
        ("handoffContext", json!(column.handoff_context)),
        ("maxAgents", json!(column.max_agents)),
        ("firstMessageEnabled", json!(column.first_message_enabled)),
        (
            "firstMessage",
            json!(
                column
                    .first_message
                    .as_deref()
                    .unwrap_or(DEFAULT_SPAWN_PROMPT_TEMPLATE)
            ),
        ),
        (
            "firstMessageFilter",
            json!(task_filter_to_board(
                column.first_message_filter.as_ref(),
                levels
            )),
        ),
        (
            "firstMessageCondition",
            json!(column.first_message_condition),
        ),
        ("sessionTarget", json!(column.session_target)),
        ("sessionSpawnStrategy", json!(column.session_spawn_strategy)),
        ("planExitTargetId", json!(column.plan_exit_target_id)),
        ("planApproval", json!(column.plan_approval)),
    ];
    let members = members.into_iter();
    Ok(members
        .map(|(name, value)| (name.to_owned(), value))
        .collect())
}

/// `update_column`
pub(crate) fn update_column(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(column_name) = params.filled("column") else {
        return decline("column is required");
    };
    let on_board = board_to_change(params.value("board"), context, "No column was changed.")?;
    let database = context.database()?;
    let swimlanes = context.swimlanes(&database);
    let board_id = &on_board.board.id;
    let found = context.column(&database, board_id, Some(column_name), ANY_COLUMN)?;
    let column = found.swimlane;
    let mut updates = SwimlaneUpdateInput::no_change(&column.id);
    let mut changed = Vec::new();

    if let Some(name) = params.value("name") {
        updates.name = Some(cut_text(Some(name), NAME_MAX));
        changed.push("name");
    }
    updates.description = clearable(params, "description", DESCRIPTION_MAX);
    if updates.description.is_some() {
        changed.push("description");
    }
    if let Some(color) = params.value("color") {
        updates.color = Some(to_text(Some(color)));
        changed.push("color");
    }
    updates.icon = clearable(params, "icon", usize::MAX);
    if updates.icon.is_some() {
        changed.push("icon");
    }
    if let Some(auto_spawn) = params.value("autoSpawn") {
        updates.auto_spawn = Some(is_truthy(auto_spawn));
        changed.push("autoSpawn");
    }
    let message = clearable(params, "autoCommand", MESSAGE_MAX);
    if message.is_some() {
        changed.push("autoCommand");
    }
    updates.auto_command_mode = word(params, "autoCommandMode")?;
    let message_mode: Option<AutoCommandMode> = updates
        .auto_command_mode
        .as_ref()
        .and_then(OrUnknown::known);
    if message_mode.is_some() {
        changed.push("autoCommandMode");
    }
    updates.agent_override = clearable(params, "agentOverride", usize::MAX);
    if updates.agent_override.is_some() {
        changed.push("agentOverride");
    }
    updates.model_override = clearable(params, "modelOverride", MODEL_MAX);
    if updates.model_override.is_some() {
        changed.push("modelOverride");
    }
    updates.effort_override = clearable(params, "effortOverride", EFFORT_MAX);
    if updates.effort_override.is_some() {
        changed.push("effortOverride");
    }
    if params.given("permissionMode").is_some() {
        updates.permission_mode = Some(word(params, "permissionMode")?);
        changed.push("permissionMode");
    }
    if let Some(handoff_context) = params.value("handoffContext") {
        updates.handoff_context = Some(is_truthy(handoff_context));
        changed.push("handoffContext");
    }
    updates.max_agents = max_agents_param(params)?;
    if updates.max_agents.is_some() {
        changed.push("maxAgents");
    }
    let levels = context.app.settings.priority_levels();
    let first_message = FirstMessageParams::read(params, role_of(&column), &levels)?;
    changed.extend(first_message.changed());
    updates.first_message_enabled = first_message.enabled;
    updates.first_message = first_message.message;
    updates.first_message_filter = first_message.filter;
    updates.first_message_condition = first_message.condition;
    updates.session_target = word(params, "sessionTarget")?;
    if updates.session_target.is_some() {
        changed.push("sessionTarget");
    }
    updates.session_spawn_strategy = word(params, "sessionSpawnStrategy")?;
    if updates.session_spawn_strategy.is_none() {
        let target = updates.session_target.as_ref().and_then(OrUnknown::known);
        let snapped = target.and_then(|target| snapped_strategy(&column, target));
        updates.session_spawn_strategy = snapped.map(Into::into);
    }
    if updates.session_spawn_strategy.is_some() {
        changed.push("sessionSpawnStrategy");
    }
    if let Some(target) = params.given("planExitTargetColumn") {
        updates.plan_exit_target_id = Some(if target.is_null() {
            None
        } else {
            Some(plan_exit_target(target, board_id, context, &database)?)
        });
        changed.push("planExitTargetColumn");
    }
    updates.plan_approval = word(params, "planApproval")?;
    if updates.plan_approval.is_some() {
        changed.push("planApproval");
    }
    if changed.is_empty() {
        return decline(
            "No fields to update. Provide at least one of: name, description, color, icon, autoSpawn, autoCommand, autoCommandMode, agentOverride, modelOverride, effortOverride, permissionMode, handoffContext, maxAgents, firstMessageEnabled, firstMessage, firstMessageFilter, firstMessageCondition, sessionTarget, sessionSpawnStrategy, planExitTargetColumn, planApproval.",
        );
    }

    let updated = swimlanes.update(updates)?;
    let automations = context.automations(&database);
    let mut message_note = String::new();
    if let Some(message) = message {
        let now_ms = || context.now_ms();
        let written = set_column_message(
            &automations,
            &updated.id,
            message.as_deref(),
            message_mode,
            now_ms,
        )?;
        let action = match written.action {
            ColumnMessageWriteAction::Created => Some("created"),
            ColumnMessageWriteAction::Updated => Some("updated"),
            ColumnMessageWriteAction::Cleared => Some("cleared"),
            ColumnMessageWriteAction::Unchanged => None,
        };
        message_note = match action {
            None => " This column had no message to clear.".to_owned(),
            Some(action) => format!(
                " The message is the \"{}\" automation on this column's On enter group ({action}).",
                written.name.as_deref().unwrap_or("null")
            ),
        };
    } else if let Some(mode) = message_mode {
        message_note = match set_column_message_mode(&automations, &updated.id, mode)?.name {
            None => " It has no message for that delivery mode to apply to, so nothing is scheduled yet."
                .to_owned(),
            Some(name) => {
                format!(" The delivery mode is on the \"{name}\" automation on this column's On enter group.")
            }
        };
    }
    drop(database);
    let not_saved = context.app.columns.updated(&updated, Some(&column));
    Ok(CommandResponse::told(
        format!(
            "Updated {} for column \"{}\"{}.{message_note}{}",
            changed.join(", "),
            updated.name,
            on_board.note(),
            board_file_note(not_saved.as_deref())
        ),
        Value::Object(shown(&updated, &levels, context)?),
    ))
}

/// Where a new column goes, from what was asked: after To Do and before Done, in the place of the column that is
/// there now. `None` when nothing was asked.
fn position_param(params: Params<'_>, existing: &[Swimlane]) -> Result<Option<Number>> {
    let Some(asked) = params.value("position") else {
        return Ok(None);
    };
    let requested = number_of(asked).filter(|number| number.fract() == 0.0 && *number >= 0.0);
    let Some(requested) = requested else {
        return decline(format!(
            "Invalid position \"{}\". Provide a whole number >= 0, or omit it to place the column just before Done.",
            to_text(Some(asked))
        ));
    };
    let place_of = |role| existing.iter().position(|column| has_role(column, role));
    let lowest = place_of(SwimlaneRole::Todo).map_or(0, |place| place + 1);
    let highest = place_of(SwimlaneRole::Done).unwrap_or(existing.len());
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number from 0 up, and one too large is cut to the last place"
    )]
    let slot = (requested as usize).max(lowest).min(highest);
    let last = existing.last().map_or(-1.0, |column| column.position.get());
    let position = existing.get(slot).map(|column| column.position);
    Ok(Some(position.unwrap_or_else(|| Number::new(last + 1.0))))
}

/// `create_column`
pub(crate) fn create_column(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let raw_name = params.value("name").map(|name| to_text(Some(name)));
    let raw_name = trim(raw_name.as_deref().unwrap_or_default());
    if raw_name.is_empty() {
        return decline("name is required");
    }
    let name = cut(raw_name, NAME_MAX);
    let on_board = board_to_change(params.value("board"), context, "No column was created.")?;
    let board_id = &on_board.board.id;
    let database = context.database()?;
    let swimlanes = context.swimlanes(&database);
    let existing = swimlanes.list_for_board(board_id)?;
    let wanted = name.to_lowercase();
    let taken = existing
        .iter()
        .find(|column| trim(&column.name).to_lowercase() == wanted);
    if let Some(taken) = taken {
        return decline(format!(
            "A column named \"{}\" already exists. Column names must be unique.",
            taken.name
        ));
    }

    // `null` is the same as nothing here.
    let text = |name: &str, units: usize| {
        let value = params.value(name);
        value.map(|value| cut_text(Some(value), units))
    };
    let message = text("autoCommand", MESSAGE_MAX);
    let message_mode: Option<OrUnknown<AutoCommandMode>> = word(params, "autoCommandMode")?;
    let permission_mode = word(params, "permissionMode")?;
    let max_agents = max_agents_param(params)?;
    let levels = context.app.settings.priority_levels();
    let first_message = FirstMessageParams::read(params, None, &levels)?;
    let session_target: Option<OrUnknown<SessionTarget>> = word(params, "sessionTarget")?;
    let mut session_spawn_strategy = word(params, "sessionSpawnStrategy")?;
    if session_spawn_strategy.is_none() {
        let target = session_target.as_ref().and_then(OrUnknown::known);
        let usual = target.map(|target| {
            snap_spawn_strategy_to_target(
                SessionTarget::Main,
                target,
                SessionSpawnStrategy::CreateOrResume,
            )
        });
        session_spawn_strategy = usual.map(Into::into);
    }
    let plan_exit_target_id = match params.value("planExitTargetColumn") {
        None => None,
        Some(target) => Some(Some(plan_exit_target(
            target, board_id, context, &database,
        )?)),
    };
    let plan_approval = word(params, "planApproval")?;
    let position = position_param(params, &existing)?;
    let input = SwimlaneCreateInput {
        board_id: Some(board_id.clone()),
        name,
        description: text("description", DESCRIPTION_MAX).map(Some),
        color: text("color", usize::MAX),
        icon: text("icon", usize::MAX).map(Some),
        permission_mode: permission_mode.map(Some),
        auto_spawn: params.value("autoSpawn").map(is_truthy),
        auto_command: None,
        auto_command_mode: None,
        first_message_enabled: first_message.enabled,
        first_message: first_message.message,
        first_message_filter: first_message.filter,
        first_message_condition: first_message.condition,
        plan_exit_target_id,
        plan_approval,
        agent_override: text("agentOverride", usize::MAX).map(Some),
        model_override: text("modelOverride", MODEL_MAX).map(Some),
        effort_override: text("effortOverride", EFFORT_MAX).map(Some),
        handoff_context: params.value("handoffContext").map(is_truthy),
        session_target,
        session_spawn_strategy,
        max_agents,
        is_archived: None,
    };

    let created = write_transaction(&database, |connection| {
        if let Some(position) = position {
            context
                .swimlanes(connection)
                .open_slot(board_id, position)?;
        }
        let placement = SwimlanePlacement {
            position,
            ..SwimlanePlacement::default()
        };
        Ok::<_, CommandError>(context.swimlanes(connection).create(input, placement)?)
    })?;
    let mut message_note = String::new();
    if let Some(message) = message.filter(|message| !message.is_empty()) {
        let written = set_column_message(
            &context.automations(&database),
            &created.id,
            Some(&message),
            message_mode.as_ref().and_then(OrUnknown::known),
            || context.now_ms(),
        )?;
        message_note = format!(
            " Its message is the \"{}\" automation on its On enter group.",
            written.name.as_deref().unwrap_or("null")
        );
    }
    drop(database);
    let not_saved = context.app.columns.updated(&created, None);
    let mut data = shown(&created, &levels, context)?;
    data.shift_insert(6, "position".to_owned(), json!(created.position));
    Ok(CommandResponse::told(
        format!(
            "Created column \"{}\"{} at position {}.{message_note}{}",
            created.name,
            on_board.note(),
            created.position,
            board_file_note(not_saved.as_deref())
        ),
        Value::Object(data),
    ))
}

/// `delete_column`
pub(crate) fn delete_column(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(column_name) = params.filled("column") else {
        return decline("column is required");
    };
    let on_board = board_to_change(params.value("board"), context, "No column was deleted.")?;
    let database = context.database()?;
    let swimlanes = context.swimlanes(&database);
    let board_id = &on_board.board.id;
    let found = context.column(&database, board_id, Some(column_name), ANY_COLUMN)?;
    let column = found.swimlane;
    let name = &column.name;
    if let Some(role) = &column.role {
        return decline(format!(
            "Cannot delete \"{name}\": it is this board's {role} column and the board depends on it. Rename it instead if you want different wording."
        ));
    }
    let count = |sql: &str| {
        database
            .query_row(sql, [&column.id], |row| row.get::<_, u32>(0))
            .map(|count| count as usize)
    };
    let tasks = count("SELECT COUNT(*) as count FROM tasks WHERE swimlane_id = ?")?;
    if tasks > 0 {
        return decline(format!(
            "Cannot delete \"{name}\": it holds {tasks} task(s). Move them to another column with kangentic_move_task (or delete them) first, then retry."
        ));
    }
    let transitions = count(
        "SELECT COUNT(*) as count FROM swimlane_transitions WHERE from_swimlane_id = ?1 OR to_swimlane_id = ?1",
    )?;
    let automations = context
        .automations(&database)
        .list_for_column(&column.id)?
        .len();
    let plan_exits =
        count("SELECT COUNT(*) as count FROM swimlanes WHERE plan_exit_target_id = ?")?;
    let on_its_board = swimlanes.list_for_board(&column.board_id)?;
    let deleted = DeletedColumn::new(&column.id, name, &on_its_board);
    swimlanes.delete(&column.id)?;
    drop(database);
    let pruned = context.app.settings.prune_deleted_column(&deleted);
    let not_saved = context.app.columns.deleted(&column);

    let entries = pruned.removed_entries;
    let ending = if entries == 1 { "y" } else { "ies" };
    let cleaned: Vec<String> = [
        (automations, "automation(s)".to_owned()),
        (transitions, "transition(s)".to_owned()),
        (plan_exits, "plan-exit reference(s)".to_owned()),
        (entries, format!("board-profile entr{ending}")),
        (
            pruned.cleared_plan_exit_targets,
            "profile plan-exit target(s)".to_owned(),
        ),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!("{count} {what}"))
    .collect();
    let also = if cleaned.is_empty() {
        String::new()
    } else {
        format!(" Also cleaned up {}.", cleaned.join(", "))
    };
    let database = context.database()?;
    let left = list_active_swimlanes(&context.swimlanes(&database))?;
    let left: Vec<&str> = left
        .iter()
        .filter(|other| other.board_id == column.board_id)
        .map(|other| other.name.as_str())
        .collect();
    Ok(CommandResponse::told(
        format!(
            "Deleted column \"{name}\"{}.{also}{}",
            on_board.note(),
            board_file_note(not_saved.as_deref())
        ),
        json!({
            "id": column.id,
            "name": name,
            "automationsRemoved": automations,
            "transitionsRemoved": transitions,
            "planExitReferencesCleared": plan_exits,
            "profileEntriesRemoved": entries,
            "profilePlanExitTargetsCleared": pruned.cleared_plan_exit_targets,
            "remainingColumns": left,
        }),
    ))
}
