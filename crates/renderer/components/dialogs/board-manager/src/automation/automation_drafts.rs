//! `automation-drafts.ts`: the automations of the columns while the board manager edits them.
//!
//! A list goes in and a new one comes out. What a type needs is read from the manifest.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::{Locale, language, t};
use kangentic_shared_content::automations::describe::describe_automation;
use kangentic_shared_content::automations::filter::normalize_task_filter;
use kangentic_shared_content::automations::final_line_match::{
    StoredConditionKinds, condition_kinds_as_stored, text_match_source_of,
};
use kangentic_shared_content::automations::manifest::{
    AutomationColumnFacts, AutomationFieldKind, AutomationRunnability, FieldDefault,
    automation_manifest, can_column_run, is_type_offered_on_trigger, stable_automation_types,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::TEMPLATE_VARIABLE;
use kangentic_shared_types::{
    AutomationConfig, AutomationTaskFilter, AutomationTrigger, AutomationType,
    AutomationWriteInput, ColumnAutomation, Number, OrUnknown, Secret, Swimlane, TextMatchSource,
};
use kangentic_ui_common::outside::{SplicedText, TemplateSegment, TemplateVariableTrigger};
use kangentic_ui_stores_board::board::AutomationCounts;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const NEW_DRAFT_PREFIX: &str = "new:";

/// An automation while it is edited. An id with `new:` before it is not saved yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationDraft {
    pub id: String,
    pub name: String,
    pub r#type: AutomationType,
    pub trigger: AutomationTrigger,
    pub enabled: bool,
    pub config: AutomationConfig,
    /// The Condition's Agent evaluation. `None` always runs.
    pub condition: Option<String>,
    /// The Condition's Text match, on a turn end only. A draft may carry one elsewhere until it is saved.
    pub final_line: Option<String>,
    /// Whose message the Text match reads.
    pub text_match_source: TextMatchSource,
    /// The Condition's Task lines. `None` is every task.
    pub filter: Option<AutomationTaskFilter>,
    /// The Frequency. `None` is no limit.
    pub max_runs: Option<Number>,
}

/// The drafts of each column, by its id.
pub type AutomationDraftsByColumn = IndexMap<String, Vec<AutomationDraft>>;

/// The groups, in the order the pane stacks them.
pub const TRIGGERS: &[AutomationTrigger] = AutomationTrigger::ALL;

/// `new:${crypto.randomUUID()}`
pub(crate) fn new_draft_id() -> String {
    format!("{NEW_DRAFT_PREFIX}{}", uuid::Uuid::new_v4())
}

pub(crate) fn is_new_id(id: &str) -> bool {
    id.starts_with(NEW_DRAFT_PREFIX)
}

#[must_use]
pub fn is_unsaved(draft: &AutomationDraft) -> bool {
    is_new_id(&draft.id)
}

/// The row as a draft, or `None` for a type or a trigger this version does not know. The core sends no unknown trigger.
/// An unknown type, which only a newer version writes, ends the dialog with an error: `ManagerState::check_types`.
#[must_use]
pub fn to_draft(automation: &ColumnAutomation) -> Option<AutomationDraft> {
    Some(AutomationDraft {
        id: automation.id.clone(),
        name: automation.name.clone(),
        r#type: automation.r#type.known()?,
        trigger: automation.trigger.known()?,
        enabled: automation.enabled,
        config: automation.config.clone(),
        condition: automation.condition.clone(),
        final_line: automation.final_line.clone(),
        text_match_source: text_match_source_of(Some(&automation.text_match_source)),
        filter: normalize_task_filter(automation.filter.as_ref()),
        max_runs: automation.max_runs,
    })
}

/// The drafts of every column, each list in the order of [`TRIGGERS`].
#[must_use]
pub fn drafts_by_column(automations: &[ColumnAutomation]) -> AutomationDraftsByColumn {
    let mut by_column = AutomationDraftsByColumn::new();
    for automation in automations {
        if let Some(draft) = to_draft(automation) {
            by_column
                .entry(automation.swimlane_id.clone())
                .or_default()
                .push(draft);
        }
    }
    for drafts in by_column.values_mut() {
        drafts.sort_by_key(|draft| {
            TRIGGERS
                .iter()
                .position(|trigger| *trigger == draft.trigger)
        });
    }
    by_column
}

/// The columns with an automation that is no draft. A save sends the whole list of a column, and without that row
/// it would delete it.
#[must_use]
pub fn unreadable_columns(automations: &[ColumnAutomation]) -> IndexSet<String> {
    let unreadable = automations
        .iter()
        .filter(|automation| to_draft(automation).is_none());
    unreadable
        .map(|automation| automation.swimlane_id.clone())
        .collect()
}

#[must_use]
pub fn describe_draft(draft: &AutomationDraft) -> String {
    describe_automation(draft.r#type, &draft.config, language())
}

/// The rows of one group.
pub fn rows_for(
    drafts: &[AutomationDraft],
    trigger: AutomationTrigger,
) -> impl Iterator<Item = &AutomationDraft> {
    drafts.iter().filter(move |draft| draft.trigger == trigger)
}

/// The value of a field, by its key in the manifest.
#[must_use]
pub fn config_value(config: &AutomationConfig, key: &str) -> Option<Value> {
    config_object(config).shift_remove(key)
}

/// The config with another value of a field. A value the field cannot hold changes nothing.
#[must_use]
pub fn with_config_value(config: &AutomationConfig, key: &str, value: Value) -> AutomationConfig {
    let mut members = config_object(config);
    members.insert(key.to_owned(), value);
    serde_json::from_value(Value::Object(members)).unwrap_or_else(|_| config.clone())
}

/// The keys that have a value, and their values.
fn config_object(config: &AutomationConfig) -> Map<String, Value> {
    match serde_json::to_value(config) {
        Ok(Value::Object(members)) => members,
        _ => Map::new(),
    }
}

#[must_use]
pub fn default_config_for_type(automation_type: AutomationType) -> AutomationConfig {
    let mut config = AutomationConfig::default();
    for field in automation_manifest(automation_type).fields {
        if let Some(value) = field.default_value {
            let value = match value {
                FieldDefault::Text(text) => text.into(),
                FieldDefault::Number(number) => serde_json::json!(Number::new(number)),
            };
            config = with_config_value(&config, field.key, value);
        }
    }
    config
}

/// A row of a type, named for it. The name is saved, so it is English in every language.
#[must_use]
pub fn make_new_automation(
    automation_type: AutomationType,
    trigger: AutomationTrigger,
) -> AutomationDraft {
    let label = automation_manifest(automation_type)
        .label
        .in_language(Locale::En);
    AutomationDraft {
        id: new_draft_id(),
        name: format!("New {}", label.to_lowercase()),
        r#type: automation_type,
        trigger,
        enabled: true,
        config: default_config_for_type(automation_type),
        condition: None,
        final_line: None,
        text_match_source: TextMatchSource::Agent,
        filter: None,
        max_runs: None,
    }
}

/// A copy of a row for this column, with a name no other row has.
#[must_use]
pub fn copy_automation(
    source: &AutomationDraft,
    trigger: AutomationTrigger,
    taken_names: &[String],
) -> AutomationDraft {
    AutomationDraft {
        id: new_draft_id(),
        name: unique_name(&source.name, taken_names),
        trigger,
        ..source.clone()
    }
}

/// A name as two of them are compared.
fn folded(name: &str) -> String {
    js::trim(name).to_lowercase()
}

fn unique_name(wanted: &str, taken: &[String]) -> String {
    let is_taken = |name: &str| {
        taken
            .iter()
            .any(|other| folded(other) == name.to_lowercase())
    };
    let base = match js::trim(wanted) {
        "" => "Automation",
        name => name,
    };
    if !is_taken(base) {
        return base.to_owned();
    }
    let mut suffix = 2;
    loop {
        let name = format!("{base} ({suffix})");
        if !is_taken(&name) {
            return name;
        }
        suffix += 1;
    }
}

#[must_use]
pub fn append_row(drafts: &[AutomationDraft], row: AutomationDraft) -> Vec<AutomationDraft> {
    drafts.iter().cloned().chain([row]).collect()
}

#[must_use]
pub fn remove_row(drafts: &[AutomationDraft], id: &str) -> Vec<AutomationDraft> {
    drafts
        .iter()
        .filter(|draft| draft.id != id)
        .cloned()
        .collect()
}

#[must_use]
pub fn replace_row(drafts: &[AutomationDraft], row: &AutomationDraft) -> Vec<AutomationDraft> {
    let kept_or_new =
        |draft: &AutomationDraft| if draft.id == row.id { row } else { draft }.clone();
    drafts.iter().map(kept_or_new).collect()
}

#[must_use]
pub fn set_enabled(drafts: &[AutomationDraft], id: &str, enabled: bool) -> Vec<AutomationDraft> {
    let mut next = drafts.to_vec();
    for draft in next.iter_mut().filter(|draft| draft.id == id) {
        draft.enabled = enabled;
    }
    next
}

/// Moves a row to a place in its group or in another one. A type the other trigger does not have stays.
#[must_use]
pub fn move_row(
    drafts: &[AutomationDraft],
    id: &str,
    trigger: AutomationTrigger,
    index_in_group: usize,
) -> Vec<AutomationDraft> {
    let Some(moving) = drafts.iter().find(|draft| draft.id == id) else {
        return drafts.to_vec();
    };
    if !is_type_offered_on_trigger(moving.r#type, trigger) {
        return drafts.to_vec();
    }
    let others = remove_row(drafts, id);
    TRIGGERS
        .iter()
        .flat_map(|group| {
            let mut rows: Vec<AutomationDraft> = rows_for(&others, *group).cloned().collect();
            if *group == trigger {
                let row = AutomationDraft {
                    trigger,
                    ..moving.clone()
                };
                rows.insert(index_in_group.min(rows.len()), row);
            }
            rows
        })
        .collect()
}

/// Where a dropped row lands in the group, from the row it was dropped on. `None`, for the group itself, is
/// its end.
#[must_use]
pub fn drop_index_for(
    drafts: &[AutomationDraft],
    trigger: AutomationTrigger,
    over_id: Option<&str>,
) -> usize {
    rows_for(drafts, trigger)
        .position(|draft| Some(draft.id.as_str()) == over_id)
        .unwrap_or_else(|| rows_for(drafts, trigger).count())
}

/// The name of another row that reads the same, in any case and with any spaces around it.
pub fn find_name_conflict<'names>(
    names: impl IntoIterator<Item = &'names str>,
    name: &str,
) -> Option<&'names str> {
    let wanted = folded(name);
    if wanted.is_empty() {
        return None;
    }
    names.into_iter().find(|other| folded(other) == wanted)
}

/// The first row with no name.
#[must_use]
pub fn find_empty_name(drafts: &[AutomationDraft]) -> Option<&AutomationDraft> {
    drafts.iter().find(|draft| js::trim(&draft.name).is_empty())
}

/// The names of the rows, without the one with this id.
#[must_use]
pub fn taken_names_for(drafts: &[AutomationDraft], except_id: Option<&str>) -> Vec<String> {
    drafts
        .iter()
        .filter(|draft| Some(draft.id.as_str()) != except_id)
        .map(|draft| draft.name.clone())
        .collect()
}

/// What decides which rows of a column run. The last two are what its agent can report, and `None` where
/// that is not known, which allows them.
#[must_use]
pub fn column_facts(
    column: &Swimlane,
    reports_turn_end: Option<bool>,
    reports_user_messages: Option<bool>,
) -> AutomationColumnFacts {
    AutomationColumnFacts {
        auto_spawn: column.auto_spawn,
        role: column.role.as_ref().and_then(OrUnknown::known),
        reports_turn_end,
        reports_user_messages,
    }
}

/// Whether the row runs in the column, or why not.
///
/// # Errors
///
/// The reason it does not run.
pub fn can_run_row(
    draft: &AutomationDraft,
    column: &AutomationColumnFacts,
) -> AutomationRunnability {
    let source = draft_condition_kinds(draft).text_match_source;
    can_column_run(draft.r#type, column, draft.trigger, Some(source))
}

/// How many rows each group has.
#[must_use]
pub fn automation_counts(drafts: &[AutomationDraft]) -> AutomationCounts {
    count_by_trigger(drafts.iter())
}

fn count_by_trigger<'drafts>(
    drafts: impl Iterator<Item = &'drafts AutomationDraft>,
) -> AutomationCounts {
    let mut counts = AutomationCounts::default();
    for draft in drafts {
        match draft.trigger {
            AutomationTrigger::Enter => counts.enter += 1,
            AutomationTrigger::TurnEnd => counts.turn_end += 1,
            AutomationTrigger::Exit => counts.exit += 1,
        }
    }
    counts
}

fn will_run(draft: &AutomationDraft, column: &AutomationColumnFacts) -> bool {
    draft.enabled && can_run_row(draft, column).is_ok()
}

/// How many rows of each group will run: the ones that are on and that this column can run.
#[must_use]
pub fn runnable_automation_counts(
    drafts: &[AutomationDraft],
    column: &AutomationColumnFacts,
) -> AutomationCounts {
    count_by_trigger(drafts.iter().filter(|draft| will_run(draft, column)))
}

/// The rows a count of [`runnable_automation_counts`] stands for.
pub fn runnable_rows<'drafts>(
    drafts: &'drafts [AutomationDraft],
    column: &AutomationColumnFacts,
    trigger: AutomationTrigger,
) -> impl Iterator<Item = &'drafts AutomationDraft> {
    rows_for(drafts, trigger).filter(move |draft| will_run(draft, column))
}

/// A row as two of them are compared: only what its type has, and no empty value.
#[must_use]
pub fn serialize_automation(draft: &AutomationDraft) -> String {
    #[derive(Serialize)]
    struct Comparable<'draft> {
        name: &'draft str,
        r#type: AutomationType,
        trigger: AutomationTrigger,
        enabled: bool,
        config: BTreeMap<String, Value>,
        #[serde(flatten)]
        kinds: StoredConditionKinds,
        filter: Option<AutomationTaskFilter>,
        max_runs: Option<Number>,
    }
    let is_empty = |value: &Value| match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Object(members) => members.is_empty(),
        _ => false,
    };
    let comparable = Comparable {
        name: js::trim(&draft.name),
        r#type: draft.r#type,
        trigger: draft.trigger,
        enabled: draft.enabled,
        config: declared_members(draft)
            .filter(|(_, value)| !is_empty(value))
            .collect(),
        kinds: draft_condition_kinds(draft),
        filter: normalize_task_filter(draft.filter.as_ref()),
        max_runs: normalize_draft_max_runs(draft.max_runs),
    };
    serde_json::to_string(&comparable).unwrap_or_default()
}

/// The values of the config that the draft's type has a field for.
fn declared_members(draft: &AutomationDraft) -> impl Iterator<Item = (String, Value)> {
    let fields = automation_manifest(draft.r#type).fields;
    config_object(&draft.config)
        .into_iter()
        .filter(|(key, _)| fields.iter().any(|field| field.key == key))
}

/// A blank Condition is none.
#[must_use]
pub fn normalize_draft_condition(condition: Option<&str>) -> Option<&str> {
    condition
        .map(js::trim)
        .filter(|condition| !condition.is_empty())
}

/// The Condition's text kinds as they are saved. A Text match away from a turn end is dropped.
#[must_use]
pub fn draft_condition_kinds(draft: &AutomationDraft) -> StoredConditionKinds {
    condition_kinds_as_stored(
        &draft.trigger.into(),
        draft.condition.as_deref(),
        draft.final_line.as_deref(),
        Some(&draft.text_match_source.into()),
    )
}

/// A Frequency below 1 is no limit, and a part of a run does not count.
#[must_use]
pub fn normalize_draft_max_runs(max_runs: Option<Number>) -> Option<Number> {
    let whole = max_runs
        .map(Number::get)
        .filter(|runs| runs.is_finite())?
        .floor();
    (whole >= 1.0).then(|| Number::new(whole))
}

/// Whether saving a column's rows would change them. A column with no list is one with no rows.
#[must_use]
pub fn is_column_dirty(
    original: Option<&Vec<AutomationDraft>>,
    next: Option<&Vec<AutomationDraft>>,
) -> bool {
    let rows = |drafts: Option<&Vec<AutomationDraft>>| -> Vec<String> {
        drafts
            .into_iter()
            .flatten()
            .map(serialize_automation)
            .collect()
    };
    rows(original) != rows(next)
}

/// The columns whose rows changed.
#[must_use]
pub fn dirty_column_ids<'ids>(
    originals: &'ids AutomationDraftsByColumn,
    drafts: &'ids AutomationDraftsByColumn,
) -> Vec<&'ids str> {
    let added = drafts
        .keys()
        .filter(|column_id| !originals.contains_key(*column_id));
    originals
        .keys()
        .chain(added)
        .filter(|column_id| is_column_dirty(originals.get(*column_id), drafts.get(*column_id)))
        .map(String::as_str)
        .collect()
}

#[must_use]
pub fn count_automation_changes(
    originals: &AutomationDraftsByColumn,
    drafts: &AutomationDraftsByColumn,
) -> usize {
    dirty_column_ids(originals, drafts).len()
}

/// A line for each column that changed, for the question before the changes are dropped.
#[must_use]
pub fn describe_automation_changes(
    originals: &AutomationDraftsByColumn,
    drafts: &AutomationDraftsByColumn,
    name_of_column: impl Fn(&str) -> String,
) -> Vec<String> {
    let rows_of = |lists: &AutomationDraftsByColumn, column_id: &str| {
        lists.get(column_id).map_or(0, Vec::len)
    };
    dirty_column_ids(originals, drafts)
        .into_iter()
        .map(|column_id| {
            let (before, after) = (rows_of(originals, column_id), rows_of(drafts, column_id));
            let column_name = name_of_column(column_id);
            match after.cmp(&before) {
                Ordering::Greater => t!(
                    "{columnName}: added {addedCount, plural, one {# automation} other {# automations}}",
                    columnName = column_name,
                    addedCount = after - before
                ),
                Ordering::Less => t!(
                    "{columnName}: removed {removedCount, plural, one {# automation} other {# automations}}",
                    columnName = column_name,
                    removedCount = before - after
                ),
                Ordering::Equal => t!("{columnName}: edited automations", columnName = column_name),
            }
        })
        .collect()
}

/// A column that got another name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnRename {
    pub old_name: String,
    pub new_name: String,
}

/// Points every field that names a column at the column's new name. All renames count at once, so a row does
/// not follow a chain of them.
#[must_use]
pub fn rename_columns_in_drafts(
    drafts: &AutomationDraftsByColumn,
    renames: &[ColumnRename],
) -> AutomationDraftsByColumn {
    let new_name_of = |name: &str| {
        let name = folded(name);
        let rename = renames
            .iter()
            .rev()
            .find(|rename| folded(&rename.old_name) == name)?;
        Some(js::trim(&rename.new_name))
    };
    let mut next = drafts.clone();
    for row in next.values_mut().flatten() {
        let fields = automation_manifest(row.r#type).fields.iter();
        for field in fields.filter(|field| field.kind == AutomationFieldKind::Column) {
            let value = config_value(&row.config, field.key);
            if let Some(new_name) = value.as_ref().and_then(Value::as_str).and_then(new_name_of) {
                row.config = with_config_value(&row.config, field.key, new_name.into());
            }
        }
    }
    next
}

/// The whole list of one column, as a save sends it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnAutomationSave {
    pub column_id: String,
    pub automations: Vec<AutomationWriteInput>,
}

/// What a save sends. A column with no change is left out.
#[must_use]
pub fn plan_automation_save(
    originals: &AutomationDraftsByColumn,
    drafts: &AutomationDraftsByColumn,
) -> Vec<ColumnAutomationSave> {
    dirty_column_ids(originals, drafts)
        .into_iter()
        .map(|column_id| ColumnAutomationSave {
            column_id: column_id.to_owned(),
            automations: drafts
                .get(column_id)
                .into_iter()
                .flatten()
                .map(to_write_input)
                .collect(),
        })
        .collect()
}

/// The row as it is saved: only the values its type has, and no id when it is new.
#[must_use]
pub fn to_write_input(draft: &AutomationDraft) -> AutomationWriteInput {
    let kinds = draft_condition_kinds(draft);
    let config = Value::Object(declared_members(draft).collect());
    AutomationWriteInput {
        id: (!is_unsaved(draft)).then(|| draft.id.clone()),
        name: js::trim(&draft.name).to_owned(),
        r#type: draft.r#type.into(),
        trigger: draft.trigger.into(),
        enabled: draft.enabled,
        config: serde_json::from_value(config).unwrap_or_default(),
        condition: Some(kinds.condition),
        final_line: kinds.final_line,
        text_match_source: kinds.text_match_source.into(),
        filter: normalize_task_filter(draft.filter.as_ref()),
        max_runs: Some(normalize_draft_max_runs(draft.max_runs)),
    }
}

/// The drafts without a column that is about to be deleted.
#[must_use]
pub fn prune_column_rows(
    drafts: &AutomationDraftsByColumn,
    column_id: &str,
) -> AutomationDraftsByColumn {
    let mut next = drafts.clone();
    next.shift_remove(column_id);
    next
}

/// The drafts of a column that was made in this save, under the id it got.
#[must_use]
pub fn remap_draft_ids(
    drafts: &AutomationDraftsByColumn,
    from_column_id: &str,
    to_column_id: &str,
) -> AutomationDraftsByColumn {
    let mut next = drafts.clone();
    if from_column_id != to_column_id
        && let Some(rows) = drafts.get(from_column_id)
    {
        next.insert(to_column_id.to_owned(), rows.clone());
        next.shift_remove(from_column_id);
    }
    next
}

/// `value` with `inserted` in place of what is between two places, counted in UTF-16 units.
#[must_use]
pub fn splice_at_range(value: &str, start: usize, end: usize, inserted: &str) -> SplicedText {
    let units: Vec<u16> = value.encode_utf16().collect();
    let place = |place: usize| place.min(units.len());
    let mut text = units[..place(start)].to_vec();
    text.extend(inserted.encode_utf16());
    text.extend_from_slice(&units[place(end)..]);
    SplicedText {
        text: String::from_utf16_lossy(&text),
        cursor: start + js::length(inserted),
    }
}

/// The value cut into its `{{variables}}` and what is between them.
#[must_use]
pub fn split_template_segments(value: &str) -> Vec<TemplateSegment> {
    let mut segments = Vec::new();
    let mut last_index = 0;
    let plain = |text: &str| {
        (!text.is_empty()).then(|| TemplateSegment {
            text: text.to_owned(),
            variable: None,
        })
    };
    for found in TEMPLATE_VARIABLE.captures_iter(value) {
        let (Some(whole), Some(name)) = (found.get(0), found.get(1)) else {
            continue;
        };
        segments.extend(plain(&value[last_index..whole.start()]));
        segments.push(TemplateSegment {
            text: whole.as_str().to_owned(),
            variable: Some(name.as_str().to_owned()),
        });
        last_index = whole.end();
    }
    segments.extend(plain(&value[last_index..]));
    segments
}

/// The open `{{` the caret stands in, and what is typed of its name. Inside a variable that is closed, the
/// range goes on through its `}}`.
#[must_use]
pub fn detect_template_variable_trigger(
    value: &str,
    selection_start: usize,
    selection_end: usize,
) -> Option<TemplateVariableTrigger> {
    if selection_start != selection_end {
        return None;
    }
    let characters: Vec<char> = value
        .encode_utf16()
        .map(|unit| char::from_u32(unit.into()).unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    let (before, after) = characters.split_at(selection_start.min(characters.len()));
    let is_name = |character: &char| character.is_ascii_alphanumeric() || *character == '_';
    let index = (1..before.len())
        .rev()
        .find(|index| {
            let character = before[*index];
            character == '}' || js::is_space(character) || before[*index - 1..=*index] == ['{', '{']
        })
        .filter(|index| before[*index] == '{')?;
    let query = &before[index + 1..];
    if !query.iter().all(is_name) {
        return None;
    }
    let rest_of_name = after
        .iter()
        .take_while(|character| is_name(character))
        .count();
    let is_closed = after[rest_of_name..].starts_with(&['}', '}']);
    Some(TemplateVariableTrigger {
        query: query.iter().collect(),
        range_start: index - 1,
        range_end: before.len() + if is_closed { rest_of_name + 2 } else { 0 },
    })
}

/// The lines with something in them, trimmed.
pub fn parse_line_list(value: &str) -> impl Iterator<Item = &str> {
    value
        .split('\n')
        .map(js::trim)
        .filter(|line| !line.is_empty())
}

/// `Name: Value`, one a line. In the order of a JavaScript object, where names that are whole numbers come first, and
/// without `__proto__`, which is no key of one.
#[must_use]
pub fn parse_header_lines(value: &str) -> IndexMap<String, Secret> {
    let mut headers = Map::new();
    for (name, value) in parse_line_list(value).filter_map(|line| line.split_once(':')) {
        let name = js::trim(name);
        if !name.is_empty() && name != "__proto__" {
            headers.insert(name.to_owned(), js::trim(value).into());
        }
    }
    let ordered = js::in_property_order(&headers).into_iter();
    ordered
        .filter_map(|(name, value)| Some((name.clone(), Secret(value.as_str()?.to_owned()))))
        .collect()
}

#[must_use]
pub fn format_header_lines(headers: Option<&IndexMap<String, Secret>>) -> String {
    let lines: Vec<String> = headers
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{name}: {}", value.0))
        .collect();
    lines.join("\n")
}

/// A type the picker offers.
#[derive(Debug, Clone, PartialEq)]
pub struct PickerType {
    pub automation_type: AutomationType,
    /// Whether it runs in this column, or why not.
    pub runnable: AutomationRunnability,
}

/// The types this trigger has.
#[must_use]
pub fn picker_types(column: &AutomationColumnFacts, trigger: AutomationTrigger) -> Vec<PickerType> {
    stable_automation_types()
        .filter(|automation_type| is_type_offered_on_trigger(*automation_type, trigger))
        .map(|automation_type| PickerType {
            automation_type,
            runnable: can_column_run(automation_type, column, trigger, None),
        })
        .collect()
}
