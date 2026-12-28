//! `column-message.ts`: a column's message, written as the one row that sends it.

use std::collections::HashSet;

use kangentic_db_repositories::{AutomationRepository, RepositoryError, column_name_key};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutoCommandMode, AutomationConfig, AutomationTrigger, AutomationType, AutomationWriteInput,
    ColumnAutomation, OrUnknown, TextMatchSource,
};
use serde::Serialize;

const DEFAULT_MESSAGE_NAME: &str = "Message";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnMessageWriteAction {
    Created,
    Updated,
    Cleared,
    Unchanged,
}

/// What a write did, and to which row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColumnMessageWriteResult {
    pub action: ColumnMessageWriteAction,
    pub name: Option<String>,
}

const fn wrote(action: ColumnMessageWriteAction, name: Option<String>) -> ColumnMessageWriteResult {
    ColumnMessageWriteResult { action, name }
}

/// Writes the message a column sends when a task enters. A blank one, and `None`, take the row away.
/// `now_ms` is `Date.now()`.
///
/// # Errors
/// When the rows cannot be read or written.
pub fn set_column_message(
    automations: &AutomationRepository<'_>,
    swimlane_id: &str,
    message: Option<&str>,
    mode: Option<AutoCommandMode>,
    now_ms: impl FnOnce() -> f64,
) -> Result<ColumnMessageWriteResult, RepositoryError> {
    let rows = automations.list_for_column(swimlane_id)?;
    let target = first_message_row(&rows);
    let message = js::trim(message.unwrap_or_default());

    let Some(target) = target else {
        if message.is_empty() {
            return Ok(wrote(ColumnMessageWriteAction::Unchanged, None));
        }
        let taken: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        let name = unique_name(DEFAULT_MESSAGE_NAME, &taken, now_ms);
        let mut next: Vec<AutomationWriteInput> = rows.iter().map(to_write_input).collect();
        next.push(AutomationWriteInput {
            id: None,
            name: name.clone(),
            r#type: AutomationType::SendMessage.into(),
            trigger: AutomationTrigger::Enter.into(),
            enabled: true,
            config: message_config(message, mode.unwrap_or(AutoCommandMode::Immediate).into()),
            condition: None,
            final_line: None,
            text_match_source: TextMatchSource::Agent.into(),
            filter: None,
            max_runs: None,
        });
        automations.replace_for_column(swimlane_id, &next)?;
        return Ok(wrote(ColumnMessageWriteAction::Created, Some(name)));
    };

    let (action, next): (_, Vec<AutomationWriteInput>) = if message.is_empty() {
        let others = rows.iter().filter(|row| row.id != target.id);
        (
            ColumnMessageWriteAction::Cleared,
            others.map(to_write_input).collect(),
        )
    } else {
        let mode = mode.map_or_else(|| mode_of(target), OrUnknown::from);
        let write = |row: &ColumnAutomation| {
            let mut input = to_write_input(row);
            if row.id == target.id {
                input.enabled = true;
                input.config = message_config(message, mode.clone());
            }
            input
        };
        (
            ColumnMessageWriteAction::Updated,
            rows.iter().map(write).collect(),
        )
    };
    automations.replace_for_column(swimlane_id, &next)?;
    Ok(wrote(action, Some(target.name.clone())))
}

/// Changes when the column's message is sent, and leaves the row as it is otherwise.
///
/// # Errors
/// When the rows cannot be read or written.
pub fn set_column_message_mode(
    automations: &AutomationRepository<'_>,
    swimlane_id: &str,
    mode: AutoCommandMode,
) -> Result<ColumnMessageWriteResult, RepositoryError> {
    let rows = automations.list_for_column(swimlane_id)?;
    let Some(target) = first_message_row(&rows) else {
        return Ok(wrote(ColumnMessageWriteAction::Unchanged, None));
    };
    let name = Some(target.name.clone());
    if mode_of(target) == mode {
        return Ok(wrote(ColumnMessageWriteAction::Unchanged, name));
    }
    let write = |row: &ColumnAutomation| {
        let mut input = to_write_input(row);
        if row.id == target.id {
            input.config.mode = Some(mode.into());
        }
        input
    };
    let next: Vec<AutomationWriteInput> = rows.iter().map(write).collect();
    automations.replace_for_column(swimlane_id, &next)?;
    Ok(wrote(ColumnMessageWriteAction::Updated, name))
}

fn mode_of(row: &ColumnAutomation) -> OrUnknown<AutoCommandMode> {
    let mode = row.config.mode.clone();
    mode.unwrap_or(OrUnknown::Known(AutoCommandMode::Immediate))
}

fn message_config(message: &str, mode: OrUnknown<AutoCommandMode>) -> AutomationConfig {
    AutomationConfig {
        message: Some(message.to_owned()),
        mode: Some(mode),
        ..AutomationConfig::default()
    }
}

fn first_message_row(rows: &[ColumnAutomation]) -> Option<&ColumnAutomation> {
    rows.iter()
        .filter(|row| {
            row.r#type == AutomationType::SendMessage && row.trigger == AutomationTrigger::Enter
        })
        .min_by(|left, right| left.position.get().total_cmp(&right.position.get()))
}

fn to_write_input(row: &ColumnAutomation) -> AutomationWriteInput {
    AutomationWriteInput {
        id: Some(row.id.clone()),
        name: row.name.clone(),
        r#type: row.r#type.clone(),
        trigger: row.trigger.clone(),
        enabled: row.enabled,
        config: row.config.clone(),
        condition: Some(row.condition.clone()),
        final_line: row.final_line.clone(),
        text_match_source: row.text_match_source.clone(),
        filter: row.filter.clone(),
        max_runs: Some(row.max_runs),
    }
}

/// `base`, or the first of `base 2`, `base 3` and so on that no row has. `now_ms` is `Date.now()`, for the
/// column that has them all.
#[must_use]
pub fn unique_name(base: &str, taken: &[&str], now_ms: impl FnOnce() -> f64) -> String {
    let used: HashSet<String> = taken.iter().map(|name| column_name_key(name)).collect();
    if !used.contains(&base.to_lowercase()) {
        return base.to_owned();
    }
    (2..1000)
        .map(|suffix| format!("{base} {suffix}"))
        .find(|candidate| !used.contains(&candidate.to_lowercase()))
        .unwrap_or_else(|| format!("{base} {}", now_ms()))
}
