//! A column's automations, read from the file (`apply-automations.ts`).

use kangentic_db_repositories::{is_whole_max_runs, normalize_condition, normalize_max_runs};
use kangentic_i18n::{Text, Value as Shown, text};
use kangentic_shared_content::automations::filter::{BOARD_FILTER_SHAPE, task_filter_from_board};
use kangentic_shared_content::automations::final_line_match::{
    legacy_text_match, normalize_text_match, text_match_can_match, unmatchable_pattern,
};
use kangentic_shared_content::automations::first_message::read_first_message_config;
use kangentic_shared_content::automations::manifest::{
    AUTOMATION_TRIGGERS, RESERVED_AUTOMATION_KEYS, automation_manifest,
    automation_trigger_file_key, is_retired_action_type, is_type_offered_on_trigger,
    system_column_never_runs,
};
use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutomationConfig, AutomationTaskFilter, AutomationTrigger, AutomationType,
    AutomationWriteInput, Number, SwimlaneRole, TextMatchSource,
};
use serde_json::Value;

use super::format::{LegacyKey, describe_version, is_newer_file_format, trigger_keys};
use super::json::{is_malformed_list, is_nothing, keys, list, object, string_of, text};
use super::priorities::PriorityLevel;
use super::warnings::{Translate, Warnings, quoted, shown};
use crate::config::Values;

/// Makes a name that is not taken, from the wanted name and the taken ones (`uniqueName`).
pub type UniqueName = dyn Fn(&str, &[String]) -> String + Send + Sync;

/// How a file's automations are read.
#[derive(Clone, Copy)]
pub(crate) struct AutomationReading<'a> {
    /// The file's version. A file without one is the local one.
    pub format_version: Option<&'a Value>,
    pub priority_levels: &'a [PriorityLevel],
    pub translate: Translate,
    pub unique_name: &'a UniqueName,
}

/// What to do with a column's automations.
pub(crate) struct ColumnAutomationPlan {
    pub rows: Vec<AutomationWriteInput>,
    pub warnings: Vec<String>,
    /// The file has something this build cannot read, so the column's own rows stay.
    pub keep_existing: bool,
}

fn is_malformed_automations(automations: Option<&Value>) -> bool {
    !is_nothing(automations) && object(automations).is_none()
}

/// Whether any column says what its automations are.
pub(super) fn declares_automations<'a>(mut columns: impl Iterator<Item = &'a Values>) -> bool {
    columns.any(|column| column.contains_key("automations") || column.contains_key("autoCommand"))
}

/// Whether the file knows of automations. In one that does, a column without any has none.
pub(super) fn is_automation_aware<'a>(mut columns: impl Iterator<Item = &'a Values>) -> bool {
    columns.any(|column| {
        let automations = column.get("automations");
        automations.is_some() && !is_malformed_automations(automations)
    })
}

/// Whether these columns have automations that this build would lose if it wrote the file.
pub(crate) fn holds_unreadable_automations<'a>(
    mut columns: impl Iterator<Item = &'a Values>,
    reading: AutomationReading<'_>,
) -> bool {
    columns.any(|column| {
        plan_column_automations(column, reading).keep_existing
            || role_of(column).is_none()
                && read_first_message_config(
                    column.get("automations"),
                    reading.priority_levels,
                    DEFAULT_SPAWN_PROMPT_TEMPLATE,
                )
                .condition_problem
                .is_some()
    })
}

fn role_of(column: &Values) -> Option<SwimlaneRole> {
    SwimlaneRole::normalize(column.get("role")?)
}

/// Reads one column's automations.
pub(crate) fn plan_column_automations(
    column: &Values,
    reading: AutomationReading<'_>,
) -> ColumnAutomationPlan {
    let mut reader = RowReader {
        reading,
        role: role_of(column),
        column_name: shown(column.get("name")),
        warnings: Warnings::new(reading.translate),
    };
    let rows = reader.column(column);
    ColumnAutomationPlan {
        keep_existing: rows.is_none(),
        rows: rows.unwrap_or_default(),
        warnings: reader.warnings.lines,
    }
}

/// A row that this build cannot read, so the column keeps the ones it has.
struct Unreadable;

/// The row, or None for one that is passed over.
type RowRead = Result<Option<AutomationWriteInput>, Unreadable>;

struct RowReader<'a> {
    reading: AutomationReading<'a>,
    role: Option<SwimlaneRole>,
    column_name: Shown,
    warnings: Warnings,
}

impl RowReader<'_> {
    /// The rows, or None when the column keeps the ones it has.
    fn column(&mut self, column: &Values) -> Option<Vec<AutomationWriteInput>> {
        let automations = column.get("automations");
        if is_malformed_automations(automations) {
            self.warnings.push(&text!(
                "In \"{columnName}\", automations must be an object with {keys} lists. Kept the column's current automations.",
                columnName = self.column_name.clone(),
                keys = trigger_keys().collect::<Vec<_>>().join(", "),
            ));
            return None;
        }
        let mut rows = match object(automations) {
            Some(automations) => self.groups(automations)?,
            None => Vec::new(),
        };

        let auto_command = column.get("autoCommand");
        let message = text(auto_command).map(trim);
        let has_command = message.map_or(!is_nothing(auto_command), |message| !message.is_empty());
        if has_command && !LegacyKey::AutoCommand.is_readable(self.reading.format_version) {
            self.warnings.push(&text!(
                "\"{columnName}\" uses autoCommand, which file format {version} no longer reads. Kept the column's current automations.",
                columnName = self.column_name.clone(),
                version = describe_version(self.reading.format_version),
            ));
            return None;
        }
        let runs = || {
            system_column_never_runs(
                AutomationType::SendMessage,
                self.role,
                AutomationTrigger::Enter,
            )
            .is_none()
        };
        if let Some(message) = message.filter(|message| !message.is_empty())
            && rows.is_empty()
            && runs()
        {
            let mode = column
                .get("autoCommandMode")
                .filter(|mode| !mode.is_null())
                .cloned()
                .unwrap_or_else(|| "immediate".into());
            let config = Values::from_iter([
                ("message".to_owned(), message.into()),
                ("mode".to_owned(), mode),
            ]);
            rows.push(AutomationWriteInput {
                id: None,
                name: "Message".to_owned(),
                r#type: AutomationType::SendMessage.into(),
                trigger: AutomationTrigger::Enter.into(),
                enabled: true,
                config: config_from(config),
                condition: None,
                final_line: None,
                text_match_source: TextMatchSource::Agent.into(),
                filter: None,
                max_runs: None,
            });
        }
        Some(rows)
    }

    fn groups(&mut self, automations: &Values) -> Option<Vec<AutomationWriteInput>> {
        let malformed: Vec<&str> = trigger_keys()
            .filter(|key| is_malformed_list(automations.get(*key)))
            .collect();
        if !malformed.is_empty() {
            let (column_name, keys) = (self.column_name.clone(), malformed.join(", "));
            self.warnings.push(&if malformed.len() == 1 {
                text!(
                    "In \"{columnName}\", {keys} must be a list. Kept the column's current automations.",
                    columnName = column_name,
                    keys = keys,
                )
            } else {
                text!(
                    "In \"{columnName}\", {keys} must be lists. Kept the column's current automations.",
                    columnName = column_name,
                    keys = keys,
                )
            });
            return None;
        }

        let mut rows: Vec<AutomationWriteInput> = Vec::new();
        let mut taken_names: Vec<String> = Vec::new();
        let mut is_unreadable = false;
        for trigger in AUTOMATION_TRIGGERS.iter().copied() {
            let group = automations.get(automation_trigger_file_key(trigger));
            for entry in list(group).into_iter().flatten() {
                let mut row = match self.row(entry, trigger) {
                    Ok(Some(row)) => row,
                    Ok(None) => continue,
                    Err(Unreadable) => {
                        is_unreadable = true;
                        continue;
                    }
                };
                let new_name = (self.reading.unique_name)(&row.name, &taken_names);
                if new_name != row.name {
                    self.warnings.push(&text!(
                        "\"{columnName}\" has more than one automation named \"{name}\". Renamed the later one to \"{newName}\".",
                        columnName = self.column_name.clone(),
                        name = &row.name,
                        newName = &new_name,
                    ));
                    row.name = new_name;
                }
                taken_names.push(row.name.clone());
                rows.push(row);
            }
        }
        if is_unreadable {
            self.warnings.push(&text!(
                "\"{columnName}\" has an automation this build cannot read. Kept the column's current automations.",
                columnName = self.column_name.clone(),
            ));
            return None;
        }
        Some(rows)
    }

    fn row(&mut self, entry: &Value, trigger: AutomationTrigger) -> RowRead {
        let version = self.reading.format_version;
        let column_name = self.column_name.clone();
        let Some(entry) = entry.as_object() else {
            self.warnings.push(&text!(
                "An automation on \"{columnName}\" is not an object. Skipped.",
                columnName = column_name,
            ));
            return Ok(None);
        };
        let name = text(entry.get("name")).map(trim).unwrap_or_default();
        if name.is_empty() {
            self.warnings.push(&text!(
                "An automation on \"{columnName}\" has no name. Skipped.",
                columnName = column_name,
            ));
            return Ok(None);
        }
        let raw_type = text(entry.get("type")).unwrap_or_default();
        if is_retired_action_type(raw_type) {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" uses the retired type \"{rawType}\". Skipped.",
                name = name,
                columnName = column_name,
                rawType = raw_type,
            ));
            return Ok(None);
        }
        let is_send_command = raw_type == "send_command";
        if is_send_command && !LegacyKey::SendCommandType.is_readable(version) {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" uses the send_command type, which file format {version} no longer reads.",
                name = name,
                columnName = column_name,
                version = describe_version(version),
            ));
            return Err(Unreadable);
        }
        let known_type = if is_send_command {
            Ok(AutomationType::SendMessage)
        } else {
            raw_type.parse::<AutomationType>()
        };
        let Ok(automation_type) = known_type else {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" has an unknown type \"{rawType}\". Skipped.",
                name = name,
                columnName = column_name,
                rawType = raw_type,
            ));
            return Ok(None);
        };
        if !is_type_offered_on_trigger(automation_type, trigger) {
            let label = automation_manifest(automation_type).label;
            let offered: Vec<&str> = AUTOMATION_TRIGGERS
                .iter()
                .copied()
                .filter(|trigger| is_type_offered_on_trigger(automation_type, *trigger))
                .map(automation_trigger_file_key)
                .collect();
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" is a {typeLabel} row, which runs only in {offeredKeys}, not {fileKey}. Skipped.",
                name = name,
                columnName = column_name,
                typeLabel = (self.reading.translate)(&label.into()),
                offeredKeys = offered.join(", "),
                fileKey = automation_trigger_file_key(trigger),
            ));
            return Ok(None);
        }
        if system_column_never_runs(automation_type, self.role, trigger).is_some() {
            return Ok(None);
        }

        // Each of these says what it finds, so that one look at the file gives every problem.
        let keys_are_known = self.has_known_keys(entry, name, automation_type);
        let max_runs = self.max_runs(entry, name);
        let message_is_readable = self.has_readable_message(entry, name, automation_type);
        let filter = self.filter(entry, name);
        let condition = self.condition(entry, name, trigger);
        if !keys_are_known || !message_is_readable {
            return Err(Unreadable);
        }
        let (max_runs, filter, condition) = (max_runs?, filter?, condition?);
        Ok(Some(AutomationWriteInput {
            id: None,
            name: name.to_owned(),
            r#type: automation_type.into(),
            trigger: trigger.into(),
            enabled: entry.get("enabled") != Some(&Value::Bool(false)),
            config: read_config(entry, automation_type),
            condition: Some(condition.agent),
            final_line: condition.final_line,
            text_match_source: condition.source.into(),
            filter,
            max_runs: Some(max_runs),
        }))
    }

    /// A key this build does not know means something only in a file of a newer format. In any other, it is a
    /// mistake, and the row is read without it.
    fn has_known_keys(
        &mut self,
        entry: &Values,
        name: &str,
        automation_type: AutomationType,
    ) -> bool {
        if !is_newer_file_format(self.reading.format_version) {
            return true;
        }
        let unknown =
            quoted(keys(entry).filter(|key| !is_understood_row_key(Some(automation_type), key)));
        if unknown.is_empty() {
            return true;
        }
        self.warnings.push(&text!(
            "Automation \"{name}\" on \"{columnName}\" has {keys}, which this build cannot read.",
            name = name,
            columnName = self.column_name.clone(),
            keys = unknown,
        ));
        false
    }

    fn max_runs(&mut self, entry: &Values, name: &str) -> Result<Option<Number>, Unreadable> {
        let Some(raw) = entry.get("maxRuns").filter(|raw| !raw.is_null()) else {
            return Ok(None);
        };
        let Some(max_runs) = raw.as_f64().map(Number::new) else {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" has a maxRuns that is not a number.",
                name = name,
                columnName = self.column_name.clone(),
            ));
            return Err(Unreadable);
        };
        let read_as = normalize_max_runs(Some(max_runs));
        if !is_whole_max_runs(max_runs) {
            let column_name = self.column_name.clone();
            self.warnings.push(&match read_as {
                None => text!(
                    "Automation \"{name}\" on \"{columnName}\" has a maxRuns of {maxRuns}, which is not a whole number of at least 1. It runs without a limit.",
                    name = name,
                    columnName = column_name,
                    maxRuns = string_of(raw),
                ),
                Some(read_as) => text!(
                    "Automation \"{name}\" on \"{columnName}\" has a maxRuns of {maxRuns}, which is not a whole number of at least 1. Its limit is read as {readAs}.",
                    name = name,
                    columnName = column_name,
                    maxRuns = string_of(raw),
                    readAs = read_as.get(),
                ),
            });
        }
        Ok(read_as)
    }

    /// Older builds wrote a message's text as `command`.
    fn has_readable_message(
        &mut self,
        entry: &Values,
        name: &str,
        automation_type: AutomationType,
    ) -> bool {
        let is_retired = automation_type == AutomationType::SendMessage
            && !entry.contains_key("message")
            && entry.contains_key("command")
            && !LegacyKey::CommandField.is_readable(self.reading.format_version);
        if is_retired {
            self.push_retired_key(name, "command");
        }
        !is_retired
    }

    fn push_retired_key(&mut self, name: &str, key: &'static str) {
        self.warnings.push(&text!(
            "Automation \"{name}\" on \"{columnName}\" uses {key}, which file format {version} no longer reads.",
            name = name,
            columnName = self.column_name.clone(),
            key = key,
            version = describe_version(self.reading.format_version),
        ));
    }

    fn filter(
        &mut self,
        entry: &Values,
        name: &str,
    ) -> Result<Option<AutomationTaskFilter>, Unreadable> {
        let read = task_filter_from_board(entry.get("filter"), self.reading.priority_levels);
        let column_name = self.column_name.clone();
        let problem = if read.malformed {
            text!(
                "Automation \"{name}\" on \"{columnName}\" has a filter that is not {shape}.",
                name = name,
                columnName = column_name,
                shape = BOARD_FILTER_SHAPE,
            )
        } else if !read.unknown_priorities.is_empty() {
            text!(
                "Automation \"{name}\" on \"{columnName}\" has a filter priority {priorities} that is not one of this project's priority levels.",
                name = name,
                columnName = column_name,
                priorities = quoted(read.unknown_priorities.iter()),
            )
        } else {
            return Ok(read.filter);
        };
        self.warnings.push(&problem);
        Err(Unreadable)
    }

    fn condition(
        &mut self,
        entry: &Values,
        name: &str,
        trigger: AutomationTrigger,
    ) -> Result<ConditionRead, Unreadable> {
        let raw = entry.get("condition");
        // Both are read whatever the other gives, because each says what it finds.
        let written = match raw {
            Some(Value::String(condition)) => self.text_condition(condition, name),
            Some(Value::Object(condition)) => self.object_condition(condition, name, trigger),
            None | Some(Value::Null) => Ok(ConditionRead::default()),
            Some(_) => {
                self.warnings.push(&text!(
                    "Automation \"{name}\" on \"{columnName}\" has a condition that is not text or an object.",
                    name = name,
                    columnName = self.column_name.clone(),
                ));
                Err(Unreadable)
            }
        };
        let legacy = self.legacy_final_line(entry.get("finalLine"), name, trigger);
        let (written, legacy) = (written?, legacy?);

        let is_object = object(raw).is_some();
        let object_gave_one =
            written.final_line.is_some() || (is_object && written.agent.is_some());
        if legacy.is_some() && (object_gave_one || written.agent.is_some()) {
            let column_name = self.column_name.clone();
            self.warnings.push(&if object_gave_one {
                text!(
                    "Automation \"{name}\" on \"{columnName}\" has both a condition and a finalLine. It keeps the condition.",
                    name = name,
                    columnName = column_name,
                )
            } else {
                text!(
                    "Automation \"{name}\" on \"{columnName}\" has both a condition and a finalLine. It keeps the finalLine.",
                    name = name,
                    columnName = column_name,
                )
            });
        }
        if object_gave_one {
            return Ok(written);
        }
        Ok(ConditionRead {
            agent: written.agent.filter(|_| legacy.is_none()),
            final_line: legacy,
            source: TextMatchSource::Agent,
        })
    }

    /// Older builds wrote the agent's question as a text.
    fn text_condition(&mut self, condition: &str, name: &str) -> Result<ConditionRead, Unreadable> {
        if LegacyKey::TextCondition.is_readable(self.reading.format_version) {
            return Ok(ConditionRead {
                agent: normalize_condition(Some(condition)),
                ..ConditionRead::default()
            });
        }
        if trim(condition).is_empty() {
            return Ok(ConditionRead::default());
        }
        self.warnings.push(&text!(
            "Automation \"{name}\" on \"{columnName}\" uses a condition written as text, which file format {version} no longer reads.",
            name = name,
            columnName = self.column_name.clone(),
            version = describe_version(self.reading.format_version),
        ));
        Err(Unreadable)
    }

    fn object_condition(
        &mut self,
        condition: &Values,
        name: &str,
        trigger: AutomationTrigger,
    ) -> Result<ConditionRead, Unreadable> {
        if condition.is_empty()
            || condition
                .keys()
                .any(|kind| kind != "text" && kind != "agent")
        {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" has a condition that is not {textShape}, {agentShape} or both.",
                name = name,
                columnName = self.column_name.clone(),
                textShape = r#"{ "text": ... }"#,
                agentShape = r#"{ "agent": ... }"#,
            ));
            return Err(Unreadable);
        }
        let agent = match condition.get("agent") {
            None => Ok(None),
            Some(Value::String(agent)) => Ok(normalize_condition(Some(agent))),
            Some(_) => {
                self.warnings.push(&text!(
                    "Automation \"{name}\" on \"{columnName}\" has a condition.agent that is not text.",
                    name = name,
                    columnName = self.column_name.clone(),
                ));
                Err(Unreadable)
            }
        };
        let matched = match condition.get("text") {
            None => Ok((None, TextMatchSource::Agent)),
            Some(value) => self.text_match_value(value, name, trigger),
        };
        let (agent, (final_line, source)) = (agent?, matched?);
        Ok(ConditionRead {
            agent,
            final_line,
            source,
        })
    }

    fn text_match_value(
        &mut self,
        value: &Value,
        name: &str,
        trigger: AutomationTrigger,
    ) -> Result<(Option<String>, TextMatchSource), Unreadable> {
        let read = match value {
            Value::Object(long_form) => read_long_form(long_form),
            value => lines_of(Some(value)).map(|lines| (lines, TextMatchSource::Agent)),
        };
        let Some((lines, source)) = read else {
            let column_name = self.column_name.clone();
            self.warnings.push(&if value.is_object() {
                text!(
                    "Automation \"{name}\" on \"{columnName}\" has a condition.text that is not {shape}.",
                    name = name,
                    columnName = column_name,
                    shape = r#"{ "from": "agent" | "user", "patterns": ... }"#,
                )
            } else {
                text!(
                    "Automation \"{name}\" on \"{columnName}\" has a condition.text that is not text or a list of text.",
                    name = name,
                    columnName = column_name,
                )
            });
            return Err(Unreadable);
        };
        let matched = self.text_match(&lines.join("\n"), "condition.text", name, trigger)?;
        let source = if matched.is_some() {
            source
        } else {
            TextMatchSource::Agent
        };
        Ok((matched, source))
    }

    /// Older builds wrote a text match as `finalLine`.
    fn legacy_final_line(
        &mut self,
        final_line: Option<&Value>,
        name: &str,
        trigger: AutomationTrigger,
    ) -> Result<Option<String>, Unreadable> {
        let is_blank =
            text(final_line).map_or(is_nothing(final_line), |line| trim(line).is_empty());
        if is_blank {
            return Ok(None);
        }
        if !LegacyKey::FinalLine.is_readable(self.reading.format_version) {
            self.push_retired_key(name, "finalLine");
            return Err(Unreadable);
        }
        let Some(final_line) = text(final_line) else {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" has a finalLine that is not text.",
                name = name,
                columnName = self.column_name.clone(),
            ));
            return Err(Unreadable);
        };
        self.text_match(legacy_text_match(final_line), "finalLine", name, trigger)
    }

    fn text_match(
        &mut self,
        patterns: &str,
        key: &'static str,
        name: &str,
        trigger: AutomationTrigger,
    ) -> Result<Option<String>, Unreadable> {
        let Some(patterns) = normalize_text_match(Some(patterns)) else {
            return Ok(None);
        };
        let column_name = self.column_name.clone();
        if trigger != AutomationTrigger::TurnEnd {
            self.warnings.push(&text!(
                "Automation \"{name}\" on \"{columnName}\" has a {key} in {fileKey}. A text match reads the agent's last message, so it works in {turnEndKey} only.",
                name = name,
                columnName = column_name,
                key = key,
                fileKey = automation_trigger_file_key(trigger),
                turnEndKey = automation_trigger_file_key(AutomationTrigger::TurnEnd),
            ));
            return Err(Unreadable);
        }
        let problem: Option<Text> = if !text_match_can_match(Some(&patterns)) {
            Some(text!(
                "Automation \"{name}\" on \"{columnName}\" has a {key} with no letter, number or *, so no last line can match it and the row never runs.",
                name = name,
                columnName = column_name,
                key = key,
            ))
        } else {
            unmatchable_pattern(Some(&patterns)).map(|pattern| {
                text!(
                    "Automation \"{name}\" on \"{columnName}\" has a {key} pattern \"{pattern}\" with no letter, number or *, so it can never match.",
                    name = name,
                    columnName = column_name,
                    key = key,
                    pattern = pattern,
                )
            })
        };
        if let Some(problem) = problem {
            self.warnings.push(&problem);
        }
        Ok(Some(patterns))
    }
}

/// When a row runs.
struct ConditionRead {
    /// What the agent judges.
    agent: Option<String>,
    /// The patterns of a text match, one on each line.
    final_line: Option<String>,
    /// Whose message the patterns read.
    source: TextMatchSource,
}

impl Default for ConditionRead {
    fn default() -> Self {
        Self {
            agent: None,
            final_line: None,
            source: TextMatchSource::Agent,
        }
    }
}

fn read_long_form(value: &Values) -> Option<(Vec<&str>, TextMatchSource)> {
    if value.keys().any(|key| key != "from" && key != "patterns") {
        return None;
    }
    let source = text(value.get("from"))?.parse().ok()?;
    Some((lines_of(value.get("patterns"))?, source))
}

fn lines_of(value: Option<&Value>) -> Option<Vec<&str>> {
    match value? {
        Value::String(line) => Some(vec![line]),
        Value::Array(lines) => lines.iter().map(Value::as_str).collect(),
        _ => None,
    }
}

/// Whether this build reads this key of a row of this type.
pub(super) fn is_understood_row_key(automation_type: Option<AutomationType>, key: &str) -> bool {
    let is_field = |automation_type| {
        let fields = automation_manifest(automation_type).fields;
        fields.iter().any(|field| field.key == key)
    };
    RESERVED_AUTOMATION_KEYS.contains(&key)
        || matches!(key, "command" | "workingDir")
        || automation_type.is_some_and(is_field)
}

fn read_config(entry: &Values, automation_type: AutomationType) -> AutomationConfig {
    let mut config = Values::new();
    for field in automation_manifest(automation_type).fields {
        if let Some(value) = entry.get(field.key) {
            config.insert(field.key.to_owned(), value.clone());
        }
    }
    if automation_type == AutomationType::SendMessage
        && !config.contains_key("message")
        && let Some(command) = entry.get("command").filter(|command| command.is_string())
    {
        config.insert("message".to_owned(), command.clone());
    }
    config_from(config)
}

/// A field of the wrong type is left out, where the original keeps it as it is. The database's reader leaves
/// it out too. A write of the file keeps it there.
fn config_from(members: Values) -> AutomationConfig {
    let fitting = members
        .into_iter()
        .filter(|(name, value)| fits_config(name, value));
    read_members(fitting.collect()).unwrap_or_default()
}

fn read_members(members: Values) -> Option<AutomationConfig> {
    serde_json::from_value(Value::Object(members)).ok()
}

/// Whether a field of a row can hold this value.
pub(super) fn fits_config(name: &str, value: &Value) -> bool {
    read_members(Values::from_iter([(name.to_owned(), value.clone())])).is_some()
}
