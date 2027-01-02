//! Fills a new, empty board with columns that are written the way `kangentic.json` writes them
//! (`import-columns.ts` of 0.77.0).
//!
//! Whoever calls it made the list, with a new id for each column, To Do first and Done last. So nothing of it is checked,
//! unlike in an apply.

use std::collections::HashMap;

use kangentic_db_repositories::{AutomationRepository, RepositoryError, SwimlaneRepository};
use kangentic_shared_types::SwimlaneUpdateInput;
use serde_json::Value;

use super::apply::{ApplyContext, create_column, read_first_message, stored_texts};
use super::automations::{AutomationReading, plan_column_automations};
use super::format::CURRENT_VERSION;
use super::json::text;
use crate::config::Values;

/// The answer is what could not be carried over, in English for an agent. A copy into another project can name a
/// priority level that the project does not have.
pub(super) fn import_board_columns(
    context: &ApplyContext<'_>,
    board_id: &str,
    columns: &[Values],
) -> Result<Vec<String>, RepositoryError> {
    let swimlanes = SwimlaneRepository::new(context.connection, context.stamps);
    let automations = AutomationRepository::new(context.connection, context.stamps, context.log);
    let mut warnings: Vec<String> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    let mut id_by_name: HashMap<&str, String> = HashMap::new();
    for (position, column) in columns.iter().enumerate() {
        let name = text(column.get("name")).unwrap_or_default();
        let (first_message, problem) = read_first_message(column, None, context.priority_levels);
        if problem.is_some() {
            warnings.push(format!(
                "The first message of \"{name}\" is off on the copy, because this project cannot read its Condition."
            ));
        }
        let stored = stored_texts(context.connection, column, true)?;
        let id = create_column(&swimlanes, board_id, &stored, position, first_message)?;
        id_by_name.entry(name).or_insert_with(|| id.clone());
        ids.push(id);
    }

    let version = Value::from(CURRENT_VERSION);
    let reading = AutomationReading {
        format_version: Some(&version),
        priority_levels: context.priority_levels,
        translate: context.translate,
        unique_name: context.unique_name,
    };
    // They can name a column that comes later, so all columns are there first.
    for (column, id) in columns.iter().zip(&ids) {
        let plan = plan_column_automations(column, reading);
        warnings.extend(plan.warnings);
        if plan.keep_existing {
            // A row whose guard cannot be read would run for every task, so the column starts with none.
            let name = text(column.get("name")).unwrap_or_default();
            warnings.push(format!("The automations of \"{name}\" were not copied."));
        } else if !plan.rows.is_empty() {
            automations.replace_for_column(id, &plan.rows)?;
        }
        let target = text(column.get("planExitTarget")).filter(|name| !name.is_empty());
        let target = target.and_then(|name| id_by_name.get(name));
        if let Some(target) = target {
            swimlanes.update(SwimlaneUpdateInput {
                plan_exit_target_id: Some(Some(target.clone())),
                ..SwimlaneUpdateInput::no_change(id)
            })?;
        }
    }
    Ok(warnings)
}
