//! The automations of a board's columns (`automation-repository.ts`).

use std::collections::{HashMap, HashSet};

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_content::automations::filter::{
    remap_task_filter_priorities, task_filter_from_json, task_filter_to_json,
};
use kangentic_shared_content::automations::final_line_match::{
    condition_kinds_as_stored, normalize_text_match,
};
use kangentic_shared_content::automations::manifest::{AutomationFieldKind, automation_manifest};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutomationConfig, AutomationTrigger, AutomationType, AutomationWriteInput, ColumnAutomation,
    Number, OrUnknown, TextMatchSource,
};
use rusqlite::{Connection, Params, params};
use serde_json::{Map, Value};

use crate::boards::note_column_edited;
use crate::error::{Result, as_json};
use crate::js::parse_json;
use crate::outside::FailureLog;
use crate::sql::{Row, all, at, column, first, from_row, run};

pub struct AutomationRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
    log: &'a dyn FailureLog,
}

impl<'a> AutomationRepository<'a> {
    #[must_use]
    pub fn new(
        connection: &'a Connection,
        stamps: &'a dyn Stamps,
        log: &'a dyn FailureLog,
    ) -> Self {
        Self {
            connection,
            stamps,
            log,
        }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_all(&self) -> Result<Vec<ColumnAutomation>> {
        self.many(
            "SELECT * FROM column_automations ORDER BY swimlane_id, trigger, position ASC",
            [],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_for_column(&self, swimlane_id: &str) -> Result<Vec<ColumnAutomation>> {
        self.many(
            "SELECT * FROM column_automations WHERE swimlane_id = ? ORDER BY trigger, position ASC",
            [swimlane_id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, automation_id: &str) -> Result<Option<ColumnAutomation>> {
        let sql = "SELECT * FROM column_automations WHERE id = ?";
        Ok(first(self.connection, sql, [automation_id], |row| self.read(row))?.flatten())
    }

    /// The automations that are on, in the order they run.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_for_trigger(
        &self,
        swimlane_id: &str,
        trigger: AutomationTrigger,
    ) -> Result<Vec<ColumnAutomation>> {
        self.many(
            "SELECT * FROM column_automations WHERE swimlane_id = ? AND trigger = ? AND enabled = 1 ORDER BY position ASC",
            [swimlane_id, trigger.as_str()],
        )
    }

    /// Gives a column these automations in the place of its own. One with no id that has the name, type and
    /// trigger of an old one keeps that one's id, so its runs still count.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn replace_for_column(
        &self,
        swimlane_id: &str,
        automations: &[AutomationWriteInput],
    ) -> Result<Vec<ColumnAutomation>> {
        let now = self.stamps.now();
        write_transaction(self.connection, |connection| {
            let sql = "SELECT id, name, type, trigger, created_at FROM column_automations WHERE swimlane_id = ?";
            let mut created_at: HashMap<String, String> = HashMap::new();
            let mut id_by_identity: HashMap<String, String> = HashMap::new();
            let existing: Vec<[String; 5]> = all(connection, sql, [swimlane_id], |row| {
                Ok([
                    at(row, 0)?,
                    at(row, 1)?,
                    at(row, 2)?,
                    at(row, 3)?,
                    at(row, 4)?,
                ])
            })?;
            for [id, name, kind, trigger, created] in existing {
                id_by_identity.insert(identity(&name, &kind, &trigger), id.clone());
                created_at.insert(id, created);
            }
            let explicit: HashSet<&str> = automations
                .iter()
                .filter_map(|automation| automation.id.as_deref())
                .collect();
            run(
                connection,
                "DELETE FROM column_automations WHERE swimlane_id = ?",
                [swimlane_id],
            )?;
            let mut used: HashSet<String> = HashSet::new();
            let mut next_position: HashMap<&str, i64> = HashMap::new();
            for automation in automations {
                let trigger = automation.trigger.as_str();
                let kept = id_by_identity
                    .get(&identity(
                        &automation.name,
                        automation.r#type.as_str(),
                        trigger,
                    ))
                    .filter(|id| !explicit.contains(id.as_str()) && !used.contains(*id));
                let id = automation
                    .id
                    .as_ref()
                    .or(kept)
                    .cloned()
                    .unwrap_or_else(|| self.stamps.new_id());
                let kinds = condition_kinds_as_stored(
                    &automation.trigger,
                    automation.condition.as_ref().and_then(Option::as_deref),
                    automation.final_line.as_deref(),
                    Some(&automation.text_match_source),
                );
                // The original counts only the triggers it knows. A row with another one has no position, which the
                // table refuses.
                let position = automation.trigger.known().map(|_| {
                    let next = next_position.entry(trigger).or_default();
                    *next += 1;
                    *next - 1
                });
                run(
                    connection,
                    "INSERT INTO column_automations
                       (id, swimlane_id, name, type, trigger, position, enabled, config_json, condition, final_line, text_match_source, filter_json, max_runs, created_at, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![
                        id,
                        swimlane_id,
                        automation.name,
                        automation.r#type.as_str(),
                        trigger,
                        position,
                        automation.enabled,
                        as_json(&automation.config)?,
                        kinds.condition,
                        kinds.final_line,
                        (kinds.text_match_source == TextMatchSource::User).then_some("user"),
                        task_filter_to_json(automation.filter.as_ref()),
                        normalize_max_runs(automation.max_runs.flatten()).map(Number::get),
                        created_at.get(&id).unwrap_or(&now),
                        now,
                    ],
                )?;
                used.insert(id);
            }
            note_column_edited(connection, swimlane_id)
        })?;
        self.list_for_column(swimlane_id)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_for_column(&self, swimlane_id: &str) -> Result<()> {
        let sql = "DELETE FROM column_automations WHERE swimlane_id = ?";
        run(self.connection, sql, [swimlane_id])?;
        Ok(())
    }

    /// Gives each priority in a filter the level `new_level` has for it. Answers how many filters changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remap_filter_priorities(
        &self,
        new_level: impl Fn(Number) -> Option<Number>,
    ) -> Result<usize> {
        let sql = "SELECT id, filter_json FROM column_automations WHERE filter_json IS NOT NULL";
        let rows: Vec<(String, String)> = all(self.connection, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?))
        })?;
        let now = self.stamps.now();
        write_transaction(self.connection, |connection| {
            let sql = "UPDATE column_automations SET filter_json = ?, updated_at = ? WHERE id = ?";
            let mut changed = 0;
            for (id, filter) in rows {
                let current = task_filter_from_json(Some(&filter));
                let remapped = remap_task_filter_priorities(current.as_ref(), &new_level);
                let after = task_filter_to_json(remapped.as_ref());
                if after != task_filter_to_json(current.as_ref()) {
                    changed += run(connection, sql, (after, &now, id))?;
                }
            }
            Ok(changed)
        })
    }

    fn many(&self, sql: &str, values: impl Params) -> Result<Vec<ColumnAutomation>> {
        let rows = all(self.connection, sql, values, |row| self.read(row))?;
        Ok(rows.into_iter().flatten().collect())
    }

    /// `None` for a row with a trigger this version does not know.
    fn read(&self, row: &Row<'_>) -> rusqlite::Result<Option<ColumnAutomation>> {
        let stored: OrUnknown<AutomationTrigger> = column(row, "trigger")?;
        let Some(trigger) = stored.known() else {
            let id: String = column(row, "id")?;
            let start: String = id.chars().take(8).collect();
            tracing::warn!(
                "[automations] skipped automation {start} with an unknown trigger \"{stored}\""
            );
            return Ok(None);
        };
        let text = |name| column::<Option<String>>(row, name);
        let final_line = normalize_final_line(text("final_line")?.as_deref(), trigger);
        let source = text("text_match_source")?;
        let automation: rusqlite::Result<ColumnAutomation> = from_row!(row => ColumnAutomation {
            id, swimlane_id, name, position, enabled, created_at, updated_at;
            r#type: column(row, "type")?,
            trigger: trigger.into(),
            config: self.parse_config(&column::<String>(row, "config_json")?),
            condition: normalize_condition(text("condition")?.as_deref()),
            text_match_source: text_match_source(source.as_deref(), final_line.is_some()).into(),
            final_line,
            filter: task_filter_from_json(text("filter_json")?.as_deref()),
            max_runs: normalize_max_runs(column(row, "max_runs")?),
        });
        automation.map(Some)
    }

    fn parse_config(&self, config: &str) -> AutomationConfig {
        match parse_json(config) {
            Ok(Value::Object(members)) => config_from(members),
            Ok(_) => AutomationConfig::default(),
            Err(error) => {
                self.log.report(&error, "automation_config_parse");
                tracing::error!(
                    "[automations] could not parse a config blob; treating it as empty"
                );
                AutomationConfig::default()
            }
        }
    }
}

/// A member of the wrong type is left out, where the original hands it on. The app never writes one.
fn config_from(members: Map<String, Value>) -> AutomationConfig {
    serde_json::from_value(Value::Object(members.clone())).unwrap_or_else(|_| {
        let fits = |name: &String, value: &Value| {
            let alone = Map::from_iter([(name.clone(), value.clone())]);
            serde_json::from_value::<AutomationConfig>(Value::Object(alone)).is_ok()
        };
        let fitting = members
            .into_iter()
            .filter(|(name, value)| fits(name, value));
        serde_json::from_value(Value::Object(fitting.collect())).unwrap_or_default()
    })
}

fn text_match_source(stored: Option<&str>, has_final_line: bool) -> TextMatchSource {
    match stored {
        Some(source) if has_final_line && source != "agent" => {
            if source != "user" {
                tracing::warn!(
                    "[automations] read an unknown Text match source \"{source}\" as the user's message"
                );
            }
            TextMatchSource::User
        }
        _ => TextMatchSource::Agent,
    }
}

fn identity(name: &str, kind: &str, trigger: &str) -> String {
    format!("{}\n{kind}\n{trigger}", name.to_ascii_lowercase())
}

/// Points every automation that names a column at its new name. Answers how many changed.
///
/// Only the automations of the renamed column's own board (`board_column_ids`). A row names a column of its own
/// board, and another board can have one of the same name.
///
/// # Errors
/// When `SQLite` fails.
pub fn rename_automation_column_references(
    connection: &Connection,
    old_name: &str,
    new_name: &str,
    board_column_ids: &[&str],
) -> Result<usize> {
    let old_key = column_name_key(old_name);
    let mut changed = 0;
    for kind in AutomationType::ALL {
        let fields = automation_manifest(*kind).fields.iter();
        for field in fields.filter(|field| field.kind == AutomationFieldKind::Column) {
            let path = format!("$.{}", field.key);
            let sql = "SELECT id, swimlane_id, json_extract(config_json, ?) FROM column_automations WHERE type = ? AND json_valid(config_json)";
            let rows: Vec<(String, String, Option<String>)> =
                all(connection, sql, [&path, kind.as_str()], |row| {
                    Ok((at(row, 0)?, at(row, 1)?, at(row, 2)?))
                })?;
            for (id, column_id, target) in rows {
                if board_column_ids.contains(&column_id.as_str())
                    && target.is_some_and(|target| column_name_key(&target) == old_key)
                {
                    let sql = "UPDATE column_automations SET config_json = json_set(config_json, ?, ?) WHERE id = ?";
                    changed += run(connection, sql, [&path, new_name, &id])?;
                }
            }
        }
    }
    Ok(changed)
}

/// What two names of one column have in common (`columnNameKey` of `src/main/automations/move-target.ts`).
///
/// `automations` owns that file and uses this crate, so it takes the function from here.
#[must_use]
pub fn column_name_key(name: &str) -> String {
    js::trim(name).to_lowercase()
}

/// A condition without the space around it. `None` when nothing is left.
#[must_use]
pub fn normalize_condition(condition: Option<&str>) -> Option<String> {
    condition
        .map(js::trim)
        .filter(|condition| !condition.is_empty())
        .map(str::to_owned)
}

/// A Text match, which only a turn's end has.
#[must_use]
pub fn normalize_final_line(
    final_line: Option<&str>,
    trigger: AutomationTrigger,
) -> Option<String> {
    normalize_text_match(final_line.filter(|_| trigger == AutomationTrigger::TurnEnd))
}

#[must_use]
pub fn is_whole_max_runs(max_runs: Number) -> bool {
    max_runs.get().fract() == 0.0 && max_runs.get() >= 1.0
}

/// How often an automation may run for a task, rounded down. `None` when that is less than once.
#[must_use]
pub fn normalize_max_runs(max_runs: Option<Number>) -> Option<Number> {
    let whole = max_runs?.get().floor();
    (whole.is_finite() && whole >= 1.0).then(|| Number::new(whole))
}
