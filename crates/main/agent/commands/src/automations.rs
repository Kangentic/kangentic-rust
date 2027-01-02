//! The commands about a column's automations and their runs: `automation-commands.ts`.

use std::collections::HashSet;

use kangentic_automations::{resolve_move_target, route_of};
use kangentic_config::config::PriorityLevel;
use kangentic_db_repositories::{AutomationRunRepository, is_whole_max_runs, normalize_condition};
use kangentic_i18n::{Locale, Text, format_number};
use kangentic_shared_content::automations::describe::{
    AutomationMarksRow, describe_automation, describe_automation_marks_in_words,
};
use kangentic_shared_content::automations::filter::{
    task_filter_from_board, task_filter_read_problem, task_filter_to_board,
};
use kangentic_shared_content::automations::final_line_match::{
    AGENT_CONDITION_MAX_LENGTH, TEXT_MATCH_MAX_PATTERN_LENGTH, TEXT_MATCH_MAX_PATTERNS,
    TEXT_MATCH_UNAVAILABLE_REASON, board_condition_of, legacy_text_match, normalize_text_match,
    text_match_source_of, unmatchable_pattern,
};
use kangentic_shared_content::automations::manifest::{
    AUTOMATION_TRIGGERS, AutomationColumnFacts, AutomationStatus, automation_manifest,
    automation_move_target_name, automation_moves_task, automation_trigger_label, can_column_run,
    is_retired_action_type, is_type_offered_on_trigger, stable_automation_types,
    system_column_never_runs,
};
use kangentic_shared_domain::js::{in_property_order, length, stringify, to_fixed, trim};
use kangentic_shared_types::{
    AutomationConfig, AutomationRun, AutomationRunAgainResult, AutomationRunCheck,
    AutomationTrigger, AutomationType, AutomationWriteInput, BackgroundCallOutcome,
    ColumnAutomation, Number, OrUnknown, StringEnum, Swimlane, SwimlaneRole, Task, TextMatchSource,
};
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::board_resolver::{board_id_of_task, board_to_change, boards_to_read};
use crate::columns::board_file_note;
use crate::columns::column_resolver::{
    ANY_COLUMN, columns_named, has_role, list_active_swimlanes, role_of,
};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{entries, number_of, quoted_cut, to_text};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::running_work_guard::{
    needs_running_work_check, refuse_running_work, teardown_of_column,
};
use crate::tasks::task_resolver::resolve_task;

const RUN_HISTORY_LIMIT: u32 = 50;

fn facts_of(column: &Swimlane) -> AutomationColumnFacts {
    AutomationColumnFacts {
        auto_spawn: column.auto_spawn,
        role: role_of(column),
        reports_turn_end: None,
        reports_user_messages: None,
    }
}

/// The names of some words, such as `enter, turn_end`.
fn words<T: StringEnum>(all: impl Iterator<Item = T>, between: &str) -> String {
    let all: Vec<&str> = all.map(|word| word.as_str()).collect();
    all.join(between)
}

/// `list_automations`
pub(crate) fn list_automations(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let read = boards_to_read(params, context)?;
    let database = context.database()?;
    let swimlanes = context.swimlanes(&database);
    let automations = context.automations(&database);
    let columns = match params.value("column") {
        None => {
            let mut columns = list_active_swimlanes(&swimlanes)?;
            columns.retain(|column| read.covers(&column.id));
            columns
        }
        Some(name) => columns_named(&swimlanes, &read, &to_text(Some(name)))?,
    };
    let levels = context.app.settings.priority_levels();
    let mut lines = Vec::new();
    let mut data = Vec::new();
    for column in &columns {
        let rows = automations.list_for_column(&column.id)?;
        let label = read.column_label(&column.id, &column.name);
        if rows.is_empty() {
            lines.push(format!("{label}: no automations."));
            continue;
        }
        lines.push(format!("{label}:"));
        for trigger in AUTOMATION_TRIGGERS.iter().copied() {
            let mut group: Vec<&ColumnAutomation> =
                rows.iter().filter(|row| row.trigger == trigger).collect();
            if group.is_empty() {
                continue;
            }
            group.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
            lines.push(format!(
                "  {}:",
                automation_trigger_label(trigger).english()
            ));
            for row in group {
                lines.push(described(row, trigger, column, &levels)?);
            }
        }
        data.extend(rows.iter().map(|row| serialize_row(row, &label, &levels)));
    }
    let message = if lines.is_empty() {
        "This board has no automations.".to_owned()
    } else {
        lines.join("\n")
    };
    Ok(CommandResponse::told(
        message,
        json!({ "automations": data }),
    ))
}

/// One row, in a line.
fn described(
    row: &ColumnAutomation,
    trigger: AutomationTrigger,
    column: &Swimlane,
    levels: &[PriorityLevel],
) -> Result<String> {
    // The original fails here with JavaScript's own error, for a row that a newer version wrote.
    let Some(automation_type) = row.r#type.known() else {
        let error = format!(
            "The automation \"{}\" has the unknown type {}.",
            row.name, row.r#type
        );
        return Err(CommandError::App(error.into()));
    };
    let marks = AutomationMarksRow {
        automation_type,
        trigger,
        config: &row.config,
        condition: row.condition.as_deref(),
        final_line: row.final_line.as_deref(),
        text_match_source: text_match_source_of(Some(&row.text_match_source)),
        filter: row.filter.as_ref(),
        max_runs: row.max_runs,
    };
    let marks = describe_automation_marks_in_words(&marks, Locale::En, levels);
    let mut flags = Vec::new();
    if !row.enabled {
        flags.push("switched off".to_owned());
    }
    if let Err(reason) = can_column_run(automation_type, &facts_of(column), trigger, None) {
        flags.push(format!("cannot run: {}", reason.english()));
    }
    Ok(format!(
        "    {}. {} ({}, id {}) {}{}{}",
        Number::new(row.position.get() + 1.0),
        row.name,
        row.r#type,
        row.id,
        describe_automation(automation_type, &row.config, Locale::En),
        marks.map_or_else(String::new, |marks| format!(" ({marks})")),
        if flags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", flags.join("; "))
        },
    ))
}

/// `serializeRow`: the row as `kangentic.json` has it, with where it is.
fn serialize_row(row: &ColumnAutomation, column_name: &str, levels: &[PriorityLevel]) -> Value {
    let condition = board_condition_of(
        row.final_line.as_deref(),
        Some(&row.text_match_source),
        row.condition.as_deref(),
    );
    let mut shown = Map::new();
    for (name, value) in [
        ("id", json!(row.id)),
        ("column", json!(column_name)),
        ("name", json!(row.name)),
        ("type", json!(row.r#type)),
        ("on", json!(row.trigger)),
        ("position", json!(row.position)),
        ("enabled", json!(row.enabled)),
        ("condition", json!(condition)),
        (
            "filter",
            json!(task_filter_to_board(row.filter.as_ref(), levels)),
        ),
        ("maxRuns", json!(row.max_runs)),
    ] {
        shown.insert(name.to_owned(), value);
    }
    shown.extend(config_in_order(row));
    Value::Object(shown)
}

/// A row's settings in the order of its type's fields, which is the one the original wrote them in.
pub(crate) fn config_in_order(row: &ColumnAutomation) -> Map<String, Value> {
    let Value::Object(mut config) = json!(row.config) else {
        return Map::new();
    };
    let mut in_order = Map::new();
    let fields = row
        .r#type
        .known()
        .map(|known| automation_manifest(known).fields);
    for field in fields.unwrap_or_default() {
        if let Some(value) = config.shift_remove(field.key) {
            in_order.insert(field.key.to_owned(), value);
        }
    }
    in_order.extend(config);
    in_order
}

/// `set_automations`
pub(crate) fn set_automations(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(column_name) = params.filled("column") else {
        return decline("column is required");
    };
    let on_board = board_to_change(params.value("board"), context, "No automation was changed.")?;
    let database = context.database()?;
    let board_id = &on_board.board.id;
    let found = context.column(&database, board_id, Some(column_name), ANY_COLUMN)?;
    let column = found.swimlane;
    let Some(raw_rows) = params.given("automations").and_then(Value::as_array) else {
        return decline(
            "automations is required and must be an array. Pass [] to remove every automation on this column.",
        );
    };
    let automations = context.automations(&database);
    let own = automations.list_for_column(&column.id)?;
    let levels = context.app.settings.priority_levels();
    let mut read = RowReader {
        column: &column,
        levels: &levels,
        own_ids: own.iter().map(|row| row.id.as_str()).collect(),
        used_ids: HashSet::new(),
        names: HashSet::new(),
        warnings: Vec::new(),
    };
    let mut rows = Vec::new();
    for (index, raw) in raw_rows.iter().enumerate() {
        match read.row(raw) {
            Ok(row) => rows.push(row),
            Err(error) => {
                return decline(format!("automations[{index}]{error} Nothing was saved."));
            }
        }
    }
    let saved = automations.replace_for_column(&column.id, &rows)?;
    drop(database);
    let not_saved = context.app.columns.updated(&column, None);
    let counts: Vec<String> = AUTOMATION_TRIGGERS
        .iter()
        .map(|trigger| {
            let count = saved.iter().filter(|row| row.trigger == *trigger).count();
            let label = automation_trigger_label(*trigger).english().to_lowercase();
            format!("{count} {label}")
        })
        .collect();
    let kept = saved
        .iter()
        .filter(|row| read.own_ids.contains(row.id.as_str()))
        .count();
    let created = saved.len() - kept;
    let warnings = read.warnings;
    let heads_up = if warnings.is_empty() {
        String::new()
    } else {
        format!("\nHeads up: {}", warnings.join(" "))
    };
    let shown: Vec<Value> = saved
        .iter()
        .map(|row| serialize_row(row, &column.name, &levels))
        .collect();
    Ok(CommandResponse::told(
        format!(
            "Replaced \"{}\" automations{}: {}. {kept} kept their identity and run counts, {created} created.{}{heads_up}",
            column.name,
            on_board.note(),
            counts.join(", "),
            board_file_note(not_saved.as_deref())
        ),
        json!({ "automations": shown, "warnings": warnings, "kept": kept, "created": created }),
    ))
}

/// Reads the rows of one call. A row cannot repeat a name or an id of one before it.
struct RowReader<'a> {
    column: &'a Swimlane,
    levels: &'a [PriorityLevel],
    own_ids: HashSet<&'a str>,
    used_ids: HashSet<&'a str>,
    names: HashSet<String>,
    warnings: Vec<String>,
}

impl<'a> RowReader<'a> {
    /// The row, or what is wrong with it, to go behind `automations[0]`.
    fn row(&mut self, raw: &'a Value) -> std::result::Result<AutomationWriteInput, String> {
        let none;
        let entry = match raw {
            Value::Object(entry) => entry,
            // A list is an object too, with none of the names.
            Value::Array(_) => {
                none = Map::new();
                &none
            }
            _ => return Err(" is not an object.".to_owned()),
        };
        let text = |name: &str| entry.get(name).and_then(Value::as_str);
        let own_id = raw.get("id").and_then(Value::as_str);
        let name = trim(text("name").unwrap_or_default());
        if name.is_empty() {
            return Err(" has no name. Every automation needs one.".to_owned());
        }
        if !self.names.insert(name.to_lowercase()) {
            return Err(format!(
                ": \"{name}\" repeats a name already used on this column. Names are unique per column, ignoring case."
            ));
        }
        let automation_type = read_type(text("type").unwrap_or_default())?;
        let trigger = read_trigger(entry, automation_type)?;
        let max_runs = match entry.get("maxRuns") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_f64().map(Number::new) {
                Some(count) if is_whole_max_runs(count) => Some(count),
                _ => {
                    return Err(
                        ": maxRuns must be a whole number of at least 1 (or null for no limit)."
                            .to_owned(),
                    );
                }
            },
        };
        let condition =
            read_condition_param(entry.get("condition"), entry.get("finalLine"), trigger)
                .map_err(|error| format!(": {error}"))?;
        let filter = task_filter_from_board(entry.get("filter"), self.levels);
        if let Some(problem) = task_filter_read_problem(&filter, self.levels, "filter") {
            return Err(format!(": {problem}"));
        }
        if let Some(reason) =
            system_column_never_runs(automation_type, role_of(self.column), trigger)
        {
            let refusal = system_column_refusal(automation_type, self.column, trigger, &reason);
            return Err(format!(": {refusal}"));
        }
        if let Err(reason) = can_column_run(automation_type, &facts_of(self.column), trigger, None)
        {
            self.warnings.push(format!(
                "\"{name}\" will not run as things stand. {}",
                reason.english()
            ));
        }
        let id = own_id.filter(|id| self.own_ids.contains(id) && self.used_ids.insert(id));
        Ok(AutomationWriteInput {
            id: id.map(str::to_owned),
            name: name.to_owned(),
            r#type: automation_type.into(),
            trigger: trigger.into(),
            enabled: entry.get("enabled") != Some(&Value::Bool(false)),
            config: read_config(entry, automation_type),
            condition: Some(condition.condition),
            final_line: condition.final_line,
            text_match_source: condition.text_match_source.into(),
            filter: filter.filter,
            max_runs: Some(max_runs),
        })
    }
}

fn read_type(raw: &str) -> std::result::Result<AutomationType, String> {
    let valid = || words(stable_automation_types(), ", ");
    if is_retired_action_type(raw) {
        return Err(format!(
            ": \"{raw}\" is a retired type and Kangentic no longer runs it. Valid types: {}.",
            valid()
        ));
    }
    let known = if raw == "send_command" {
        "send_message"
    } else {
        raw
    };
    let Some(automation_type) = OrUnknown::<AutomationType>::from_text(known).known() else {
        return Err(format!(
            ": unknown type \"{raw}\". Valid types: {}.",
            valid()
        ));
    };
    if automation_manifest(automation_type).status == AutomationStatus::Legacy {
        return Err(format!(
            ": \"{known}\" is a legacy type that cannot be created. It survives only on boards that already had one. Valid types: {}.",
            valid()
        ));
    }
    Ok(automation_type)
}

fn read_trigger(
    entry: &Map<String, Value>,
    automation_type: AutomationType,
) -> std::result::Result<AutomationTrigger, String> {
    let raw = ["on", "trigger"]
        .into_iter()
        .find_map(|name| entry.get(name).filter(|value| !value.is_null()));
    let trigger = match raw {
        None => AutomationTrigger::Enter,
        Some(raw) => {
            let known = raw.as_str().map(OrUnknown::<AutomationTrigger>::from_text);
            known.and_then(|trigger| trigger.known()).ok_or_else(|| {
                format!(
                    ": unknown \"on\" value {}. Valid values: {}.",
                    stringify(raw),
                    words(AUTOMATION_TRIGGERS.iter().copied(), ", ")
                )
            })?
        }
    };
    if is_type_offered_on_trigger(automation_type, trigger) {
        return Ok(trigger);
    }
    let offered = AUTOMATION_TRIGGERS
        .iter()
        .copied()
        .filter(|candidate| is_type_offered_on_trigger(automation_type, *candidate));
    let reason = automation_manifest(automation_type).trigger_unavailable_reason;
    let reason = reason.map_or_else(String::new, |reason| format!(" {}", reason.english()));
    Err(format!(
        ": a {automation_type} row runs only on {}, not {trigger}.{reason}",
        words(offered, " or ")
    ))
}

/// `systemColumnRefusal`: why a row cannot go on To Do or Done, and where it can.
fn system_column_refusal(
    automation_type: AutomationType,
    column: &Swimlane,
    trigger: AutomationTrigger,
    reason: &Text,
) -> String {
    let label_of = |trigger| automation_trigger_label(trigger).english();
    let reason = reason.english();
    let mut letters = reason.chars();
    let first = letters.next().map(|first| first.to_lowercase().to_string());
    let why = first.unwrap_or_default() + letters.as_str();
    let way_out = if trigger == AutomationTrigger::TurnEnd {
        "Put it on a column that starts an agent.".to_owned()
    } else if has_role(column, SwimlaneRole::Done) {
        let exit = label_of(AutomationTrigger::Exit);
        format!("Put it on the {exit} of the column before {}.", column.name)
    } else {
        let enter = label_of(AutomationTrigger::Enter);
        format!("Put it on the next column's {enter}.")
    };
    format!(
        "\"{}\" can't go on {}'s {}: {why} {way_out}",
        automation_manifest(automation_type).label.english(),
        column.name,
        label_of(trigger)
    )
}

/// `readConfig`: the values of the type's own fields. The original saves each as it came.
///
/// An agent sends a webhook's headers as text, one line for each, and the original never reads the lines: as it sends
/// the webhook it spreads the text, which makes a header of every character, `0: A`. That map is what is saved here,
/// because the shared type holds no text. The webhook that goes out is the same. Any other value of the wrong type,
/// which the tool list lets no agent send, is left out.
fn read_config(entry: &Map<String, Value>, automation_type: AutomationType) -> AutomationConfig {
    let config_of = |values: Map<String, Value>| serde_json::from_value(Value::Object(values));
    let mut values = Map::new();
    for field in automation_manifest(automation_type).fields {
        if let Some(value) = entry.get(field.key) {
            let value = match value {
                Value::String(_) if field.key == "headers" => Value::Object(entries(value)),
                value => value.clone(),
            };
            let alone = Map::from_iter([(field.key.to_owned(), value)]);
            if config_of(alone.clone()).is_ok_and(|_: AutomationConfig| true) {
                values.extend(alone);
            }
        }
    }
    if automation_type == AutomationType::SendMessage && !values.contains_key("message") {
        // The name it had as `send_command`.
        if let Some(command) = entry.get("command").filter(|command| command.is_string()) {
            values.insert("message".to_owned(), command.clone());
        }
    }
    config_of(values).unwrap_or_default()
}

/// A row's two kinds of condition.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ConditionRead {
    pub(crate) condition: Option<String>,
    pub(crate) final_line: Option<String>,
    pub(crate) text_match_source: TextMatchSource,
}

/// `readConditionParam`
pub(crate) fn read_condition_param(
    raw_condition: Option<&Value>,
    raw_final_line: Option<&Value>,
    trigger: AutomationTrigger,
) -> std::result::Result<ConditionRead, String> {
    let mut condition = None;
    let mut text_match = None;
    let mut text_field = "condition.text";
    let mut source = TextMatchSource::Agent;
    let sentence = |text: &str, field: &str| {
        if length(text) > AGENT_CONDITION_MAX_LENGTH {
            return Err(format!(
                "{field} is longer than {AGENT_CONDITION_MAX_LENGTH} characters; shorten the sentence."
            ));
        }
        Ok(normalize_condition(Some(text)))
    };
    match raw_condition {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => condition = sentence(text, "condition")?,
        Some(Value::Object(kinds)) => {
            if kinds.is_empty() || kinds.keys().any(|kind| kind != "text" && kind != "agent") {
                return Err(
                    "condition must hold \"text\", \"agent\", or both, and no other key."
                        .to_owned(),
                );
            }
            if let Some(agent) = kinds.get("agent") {
                let Some(text) = agent.as_str() else {
                    return Err(
                        "condition.agent must be a sentence for the Automation agent to judge."
                            .to_owned(),
                    );
                };
                condition = sentence(text, "condition.agent")?;
            }
            if let Some(value) = kinds.get("text") {
                let mut patterns = Some(value);
                if let Value::Object(long_form) = value {
                    let mut keys = in_property_order(long_form).into_iter().map(|(key, _)| key);
                    let extra = keys.find(|key| *key != "from" && *key != "patterns");
                    if let Some(extra) = extra {
                        return Err(format!(
                            "condition.text has an unknown key \"{extra}\"; its long form is {{ \"from\": \"agent\" | \"user\", \"patterns\": pattern or [patterns] }}."
                        ));
                    }
                    source = match long_form.get("from").and_then(Value::as_str) {
                        Some("agent") => TextMatchSource::Agent,
                        Some("user") => TextMatchSource::User,
                        _ => {
                            return Err("condition.text.from must be \"agent\" (the agent's last line) or \"user\" (your messages in the turn).".to_owned());
                        }
                    };
                    patterns = long_form.get("patterns");
                    text_field = "condition.text.patterns";
                }
                let patterns: Option<Vec<&str>> = match patterns {
                    Some(Value::String(pattern)) => Some(vec![pattern]),
                    Some(Value::Array(patterns)) => patterns.iter().map(Value::as_str).collect(),
                    _ => None,
                };
                let Some(patterns) = patterns else {
                    return Err(format!(
                        "{text_field} must be a pattern or a list of patterns, each text."
                    ));
                };
                text_match = normalize_text_match(Some(&patterns.join("\n")));
            }
        }
        Some(_) => {
            return Err("condition must be { \"text\": pattern or [patterns] } or { \"agent\": sentence } (or null to always run).".to_owned());
        }
    }
    match raw_final_line {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => {
            let legacy = normalize_text_match(Some(legacy_text_match(text)));
            if legacy.is_some() {
                if text_match.is_some() || condition.is_some() {
                    return Err("give a condition or a finalLine, not both; finalLine is the old key for condition: { \"text\": ... }.".to_owned());
                }
                text_match = legacy;
                text_field = "finalLine";
                source = TextMatchSource::Agent;
            }
        }
        Some(_) => {
            return Err("finalLine must be text (or null for no text match); condition: { \"text\": ... } is the current key.".to_owned());
        }
    }
    if let Some(text_match) = &text_match {
        check_text_match(text_match, text_field, trigger)?;
    }
    Ok(ConditionRead {
        condition,
        text_match_source: if text_match.is_some() {
            source
        } else {
            TextMatchSource::Agent
        },
        final_line: text_match,
    })
}

fn check_text_match(
    text_match: &str,
    field: &str,
    trigger: AutomationTrigger,
) -> std::result::Result<(), String> {
    if trigger != AutomationTrigger::TurnEnd {
        return Err(format!(
            "{field} runs on turn_end rows only, not {trigger}; use condition.agent or set on: \"turn_end\". {}",
            TEXT_MATCH_UNAVAILABLE_REASON.english()
        ));
    }
    let count = text_match.split('\n').count();
    if count > TEXT_MATCH_MAX_PATTERNS {
        return Err(format!(
            "{field} has {count} patterns; keep it to {TEXT_MATCH_MAX_PATTERNS} or fewer."
        ));
    }
    let too_long = text_match
        .split('\n')
        .find(|line| length(line) > TEXT_MATCH_MAX_PATTERN_LENGTH);
    if let Some(line) = too_long {
        return Err(format!(
            "{field} pattern {} is longer than {TEXT_MATCH_MAX_PATTERN_LENGTH} characters; shorten it.",
            quoted_cut(line, 40, "...")
        ));
    }
    if let Some(pattern) = unmatchable_pattern(Some(text_match)) {
        return Err(format!(
            "{field} {} has no letter, number or *, so it can never match a line; give it a word or a *, or remove it.",
            stringify(&json!(pattern))
        ));
    }
    Ok(())
}

/// The task that a command names, by its id or its number, with or without a `#`.
fn named_task(selector: &Value, context: &CommandContext, database: &Connection) -> Result<Task> {
    match task_of(selector, context, database)? {
        Some(task) => Ok(task),
        None => decline(format!(
            "No task matches \"{}\". Pass a task id or its #number.",
            to_text(Some(selector))
        )),
    }
}

fn task_of(
    selector: &Value,
    context: &CommandContext,
    database: &Connection,
) -> Result<Option<Task>> {
    let selector = to_text(Some(selector));
    let name = selector.strip_prefix('#').unwrap_or(&selector);
    Ok(resolve_task(&context.tasks(database), name)?)
}

/// The board of the task that is named, which says where the column is when no board is.
fn board_of_named_task(
    selector: Option<&Value>,
    context: &CommandContext,
) -> Result<Option<Value>> {
    let Some(selector) = selector else {
        return Ok(None);
    };
    let database = context.database()?;
    let Some(task) = task_of(selector, context, &database)? else {
        return Ok(None);
    };
    Ok(Some(board_id_of_task(&task, context, &database)?.into()))
}

/// `clampLimit`. The original rounds down after it looked for a limit above 0, so one below 1 reads no runs.
fn clamp_limit(raw: Option<&Value>) -> u32 {
    match raw.and_then(number_of) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a number from 0 to the limit"
        )]
        Some(limit) if limit.is_finite() && limit > 0.0 => {
            limit.floor().min(f64::from(RUN_HISTORY_LIMIT)) as u32
        }
        _ => RUN_HISTORY_LIMIT,
    }
}

/// `get_automation_runs`
pub(crate) fn get_automation_runs(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let limit = clamp_limit(params.given("limit"));
    if let Some(selector) = params.value("task") {
        let database = context.database()?;
        let run_log = AutomationRunRepository::new(&database, &*context.app.stamps);
        let task = named_task(selector, context, &database)?;
        let runs = run_log.list_for_task(&task.id, limit)?;
        return Ok(render_runs(
            &runs,
            &format!("task #{}", task.display_id),
            context,
        ));
    }
    let Some(name) = params.value("column") else {
        return decline(
            "Pass task (a task id or #number) or column (a column name) to say whose runs to read.",
        );
    };
    let read = boards_to_read(params, context)?;
    let database = context.database()?;
    let run_log = AutomationRunRepository::new(&database, &*context.app.stamps);
    let swimlanes = context.swimlanes(&database);
    let columns = columns_named(&swimlanes, &read, &to_text(Some(name)))?;
    let automations = context.automations(&database);
    let mut runs = Vec::new();
    for column in &columns {
        for row in automations.list_for_column(&column.id)? {
            runs.extend(run_log.list_for_automation(&row.id, limit)?);
        }
    }
    // The original's order puts the later one of two runs of one moment first.
    runs.reverse();
    runs.sort_by(|left, right| right.started_at.cmp(&left.started_at));
    runs.truncate(limit as usize);
    let labels: Vec<String> = columns
        .iter()
        .map(|column| format!("\"{}\"", read.column_label(&column.id, &column.name)))
        .collect();
    let word = if labels.len() == 1 {
        "column"
    } else {
        "columns"
    };
    let subject = format!("{word} {}", labels.join(" and "));
    Ok(render_runs(&runs, &subject, context))
}

/// `renderRuns`
fn render_runs(runs: &[AutomationRun], subject: &str, context: &CommandContext) -> CommandResponse {
    if runs.is_empty() {
        let message = format!("No automation runs recorded for {subject}.");
        return CommandResponse::told(message, json!({ "runs": [] }));
    }
    let lines: Vec<String> = runs.iter().map(|run| run_line(run, context)).collect();
    CommandResponse::told(
        format!(
            "{} automation run(s) for {subject}, newest first:\n{}",
            runs.len(),
            lines.join("\n")
        ),
        json!({ "runs": runs }),
    )
}

fn run_line(run: &AutomationRun, context: &CommandContext) -> String {
    let mut line = format!(
        "{} {} ({}, on {}): {}",
        run.started_at, run.automation_name, run.r#type, run.trigger, run.status
    );
    if run.attempts.get() > 1.0 {
        line += &format!(" after {} attempts", run.attempts);
    }
    if let Some(detail) = run.detail.as_deref().filter(|detail| !detail.is_empty()) {
        line += &format!(" - {detail}");
    }
    let verdicts = [
        ("condition", run.condition_met, &run.condition_reason),
        ("text match", run.final_line_met, &run.final_line_reason),
    ];
    for (what, met, reason) in verdicts {
        let Some(met) = met else { continue };
        let met = if met { "met" } else { "not met" };
        let reason = reason.as_deref().filter(|reason| !reason.is_empty());
        let reason = reason.map_or_else(String::new, |reason| format!(": {reason}"));
        line += &format!(" [{what} {met}{reason}]");
    }
    if let Some(Some(check)) = &run.check {
        line += "\n";
        line += &check_line(check, context);
    }
    line
}

/// `formatCallCost`
fn call_cost(cost_usd: f64) -> String {
    let digits = if cost_usd < 0.01 { 4 } else { 2 };
    format!("${}", to_fixed(cost_usd, digits))
}

/// `formatCheckLine`: the agent that judged a condition, and what that took.
fn check_line(check: &AutomationRunCheck, context: &CommandContext) -> String {
    let agent = context.app.agents.display_name(&check.agent);
    let agent = agent.as_deref().unwrap_or(&check.agent);
    let model = [
        Some(check.model.as_deref().unwrap_or("default model")),
        check.effort.as_deref(),
    ];
    let model: Vec<&str> = model
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect();
    let tokens = |count: Option<Number>| format_number(Locale::En, count.map_or(0.0, Number::get));
    let usage = if check.input_tokens.is_none() {
        "usage not reported".to_owned()
    } else {
        let cost = check
            .cost_usd
            .map(|cost| format!(", {}", call_cost(cost.get())));
        format!(
            "{} fresh input + {} output, {} cache write, {} cache read{}",
            tokens(check.input_tokens),
            tokens(check.output_tokens),
            tokens(check.cache_creation_input_tokens),
            tokens(check.cache_read_input_tokens),
            cost.unwrap_or_default()
        )
    };
    let outcome = match check.outcome.known() {
        Some(BackgroundCallOutcome::Succeeded) => "",
        Some(BackgroundCallOutcome::TimedOut) => ", timed out",
        _ => ", failed",
    };
    let shared = if check.rows_answered.get() > 1.0 {
        format!(", one call for {} rows", check.rows_answered)
    } else {
        String::new()
    };
    format!(
        "  checked by {agent} ({}): {usage}, {}s{outcome}{shared}",
        model.join(", "),
        to_fixed(check.duration_ms.get() / 1000.0, 1)
    )
}

/// `run_automation`
pub(crate) async fn run_automation(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let (Some(column_name), Some(automation_name)) =
        (params.filled("column"), params.filled("automation"))
    else {
        return decline(
            "column and automation are both required, naming the column and the automation on it.",
        );
    };
    let board = match params.value("board") {
        Some(board) => Some(board.clone()),
        None => board_of_named_task(params.value("task"), context)?,
    };
    let on_board = board_to_change(board.as_ref(), context, "Nothing ran.")?;
    let database = context.database()?;
    let board_id = &on_board.board.id;
    let found = context.column(&database, board_id, Some(column_name), ANY_COLUMN)?;
    let column = found.swimlane;
    let rows = context.automations(&database).list_for_column(&column.id)?;
    let key = |name: &str| trim(name).to_lowercase();
    let wanted = key(automation_name);
    let Some(automation) = rows.iter().find(|row| key(&row.name) == wanted) else {
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        let names = names.join(", ");
        let has = if names.is_empty() {
            " It has none.".to_owned()
        } else {
            format!(" It has: {names}.")
        };
        return decline(format!(
            "\"{}\" has no automation named \"{automation_name}\".{has}",
            column.name
        ));
    };
    let Some(selector) = params.value("task") else {
        return decline(
            "task is required: an automation runs against one task, and this one has no move to infer it from.",
        );
    };
    let task = named_task(selector, context, &database)?;
    let mover = automation
        .r#type
        .known()
        .filter(|known| automation_moves_task(*known));
    let mut teardown = None;
    if let Some(mover) = mover
        && needs_running_work_check(context, &task)
    {
        if task.swimlane_id != column.id {
            return decline(format!(
                "#{} \"{}\" is no longer in {}, so this row cannot move it.",
                task.display_id, task.title, column.name
            ));
        }
        let columns = context.swimlanes(&database).list_all()?;
        let requested = automation_move_target_name(mover, &automation.config);
        let target = resolve_move_target(&columns, &column.id, requested, route_of(&task));
        teardown = target
            .ok()
            .and_then(|target| teardown_of_column(&target, Some(&column)));
    }
    drop(database);
    if let Some(teardown) = teardown {
        let refusal = refuse_running_work(context, &task, &teardown, &context.project_id).await;
        if let Some(refusal) = refusal {
            return decline(refusal);
        }
    }
    let result = context
        .app
        .automations
        .run_again(&automation.id, &task.id)
        .await?;
    let data = json!(result);
    match result {
        AutomationRunAgainResult::Failed { error, .. } => decline(error),
        AutomationRunAgainResult::Ok {
            automation_name,
            column_name,
            status,
            detail,
            ..
        } => {
            let detail = detail.filter(|detail| !detail.is_empty());
            let detail = detail.map_or_else(String::new, |detail| format!(". {detail}"));
            Ok(CommandResponse::told(
                format!(
                    "Ran \"{automation_name}\" ({column_name}) against task #{}'s current state: {status}{detail}",
                    task.display_id
                ),
                data,
            ))
        }
    }
}
