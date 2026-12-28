//! `row-guards.ts`: what has to hold before a row runs.

use kangentic_db_repositories::{AutomationRunRepository, RepositoryError};
use kangentic_shared_content::automations::filter::{has_task_filter, matches_task_filter};
use kangentic_shared_content::automations::final_line_match::text_match_source_of as stored_source_of;
use kangentic_shared_content::automations::manifest::automation_needs_agent;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationTrigger, ColumnAutomation, Number, Task, TextMatchSource};

/// A text with something in it, as JavaScript's `||` takes it.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn is_filled(text: Option<&str>) -> bool {
    text.is_some_and(|text| !js::trim(text).is_empty())
}

/// Whether the Automation agent has to answer something before the row runs.
#[must_use]
pub fn has_condition(row: &ColumnAutomation) -> bool {
    is_filled(row.condition.as_deref())
}

/// The row's Text match, which only a turn end checks.
#[must_use]
pub fn final_line_of(row: &ColumnAutomation) -> Option<&str> {
    row.final_line
        .as_deref()
        .filter(|text| row.trigger == AutomationTrigger::TurnEnd && is_filled(Some(text)))
}

#[must_use]
pub fn has_final_line(row: &ColumnAutomation) -> bool {
    final_line_of(row).is_some()
}

#[must_use]
pub fn text_match_source_of(row: &ColumnAutomation) -> TextMatchSource {
    stored_source_of(Some(&row.text_match_source))
}

#[must_use]
pub const fn has_frequency_limit(row: &ColumnAutomation) -> bool {
    row.max_runs.is_some()
}

/// Why the row does not run again on this task, or `None` when it may.
///
/// # Errors
/// When the runs cannot be read.
pub fn frequency_limit_reason(
    row: &ColumnAutomation,
    runs: &AutomationRunRepository<'_>,
    task_id: &str,
) -> Result<Option<String>, RepositoryError> {
    let Some(limit) = row.max_runs else {
        return Ok(None);
    };
    if runs.count_runs(&row.id, task_id)? < limit {
        return Ok(None);
    }
    Ok(Some(if limit == Number::new(1.0) {
        "Already ran once on this task, its limit.".to_owned()
    } else {
        format!("Already ran {limit} times on this task, its limit.")
    }))
}

/// Whether the row cannot be judged, or its fields filled, without what the agent last said.
#[must_use]
pub fn needs_agent_reply(row: &ColumnAutomation) -> bool {
    has_condition(row)
        || (has_final_line(row) && text_match_source_of(row) == TextMatchSource::Agent)
        || serde_json::to_string(&row.config).is_ok_and(|config| config.contains("{{agentReply}}"))
}

/// Whether the row's Text match reads what the user wrote.
#[must_use]
pub fn has_user_text_match(row: &ColumnAutomation) -> bool {
    has_final_line(row) && text_match_source_of(row) == TextMatchSource::User
}

/// Whether a turn that the owner took part in holds the row back: it would message the agent, and nothing says
/// when.
#[must_use]
pub fn held_for_owner(row: &ColumnAutomation) -> bool {
    row.r#type.known().is_some_and(automation_needs_agent)
        && !has_condition(row)
        && !has_final_line(row)
}

#[must_use]
pub fn has_guard(row: &ColumnAutomation) -> bool {
    has_task_filter(row.filter.as_ref()) || has_guard_besides_task_lines(row)
}

#[must_use]
pub fn has_guard_besides_task_lines(row: &ColumnAutomation) -> bool {
    has_condition(row) || has_final_line(row) || has_frequency_limit(row)
}

/// Whether the task has a priority and a label that the row asks for.
#[must_use]
pub fn row_matches_task_filter(row: &ColumnAutomation, task: &Task) -> bool {
    matches_task_filter(row.filter.as_ref(), task.priority, &task.labels)
}
