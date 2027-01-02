//! The columns and the tasks of a board: `inventory-commands.ts`.

use std::collections::HashSet;

use kangentic_automations::workflows::RowRules;
use kangentic_shared_domain::js::{join_spaces, trim};
use kangentic_shared_domain::workflows::route_candidates;
use kangentic_shared_types::{AutomationTrigger, Number, PermissionMode, SessionTarget, Swimlane};
use kangentic_workflows::{column_exit_rows, is_send_back_only};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::board_resolver::boards_to_read;
use crate::columns::column_resolver::{columns_with_name, is_done, list_board_columns, role_of};
use crate::columns::column_task_order::column_tasks_in_order;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::count;
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_edit_note::{agent_can_run, agent_state_name};

/// The columns whose own automations leave a task there for a person: `boardWaitColumnIds` with no route.
fn person_gates(context: &CommandContext, columns: &[Swimlane]) -> Result<HashSet<String>> {
    let database = context.database()?;
    let automations = context.automations(&database);
    let mut gates = HashSet::new();
    for column in route_candidates(columns) {
        let rows = automations.get_for_trigger(&column.id, AutomationTrigger::TurnEnd)?;
        let exits = column_exit_rows(&RowRules, &rows, columns, column, None, |_| None);
        if is_send_back_only(column, &exits) {
            gates.insert(column.id.clone());
        }
    }
    Ok(gates)
}

/// `list_columns`
pub(crate) fn list_columns(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let read = boards_to_read(params, context)?;
    let columns = list_board_columns(&context.swimlanes(&*context.database()?))?;
    let boards = read.by_board(columns);
    // Board by board, because a row that moves a card names a column of its own board.
    let mut gates = HashSet::new();
    for columns in &boards {
        gates.extend(person_gates(context, columns)?);
    }
    let database = context.database()?;
    let tasks = context.tasks(&database);
    let mut listed = Vec::new();
    for column in boards.iter().flatten() {
        let mut entry = Map::new();
        entry.insert("name".to_owned(), json!(column.name));
        if let Some(board) = read.board_name(&column.id) {
            entry.insert("board".to_owned(), json!(board));
        }
        entry.insert("role".to_owned(), json!(column.role));
        entry.insert(
            "taskCount".to_owned(),
            json!(count(tasks.list(Some(&column.id))?.len())),
        );
        if is_done(column) {
            let completed = tasks.count_archived(read.board_of_done(column))?;
            entry.insert("completedCount".to_owned(), json!(completed));
        }
        if column.session_target == SessionTarget::Isolated {
            entry.insert("sessionTarget".to_owned(), json!("isolated"));
        }
        let description = join_spaces(column.description.as_deref().unwrap_or_default());
        let description = trim(&description);
        if !description.is_empty() {
            entry.insert("description".to_owned(), json!(description));
        }
        if column
            .permission_mode
            .as_ref()
            .is_some_and(|mode| *mode == PermissionMode::Plan)
        {
            entry.insert("planApproval".to_owned(), json!(column.plan_approval));
        }
        if gates.contains(&column.id) {
            entry.insert("personGate".to_owned(), json!(true));
        }
        listed.push(Value::Object(entry));
    }
    Ok(CommandResponse::data(Value::Array(listed)))
}

/// One task of the answer to `list_tasks`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedTask {
    pub id: String,
    pub display_id: Number,
    pub title: String,
    pub description: String,
    pub column: String,
    /// The column's board, when the list covers several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// Its place in the column, counted from 0.
    pub position: Number,
    pub labels: Vec<String>,
    /// `running`, `starting`, `queued`, `suspended` or `none`. Missing where no agent can run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_state: Option<String>,
}

/// `list_tasks`
pub(crate) fn list_tasks(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let read = boards_to_read(params, context)?;
    let database = context.database()?;
    let tasks = context.tasks(&database);
    let mut columns = list_board_columns(&context.swimlanes(&database))?;
    columns.retain(|column| read.covers(&column.id));
    if let Some(name) = params.filled("column") {
        let named = columns_with_name(&columns, name);
        if named.is_empty() {
            return decline(format!(
                "Column \"{name}\" not found. Available columns: {}",
                read.labels_of(&columns)
            ));
        }
        columns = named;
    }
    let mut listed = Vec::new();
    for column in &columns {
        let board = read.board_name(&column.id);
        let role = role_of(column);
        for (slot, task) in column_tasks_in_order(context, &tasks, column)?
            .into_iter()
            .enumerate()
        {
            let state = agent_can_run(&task, role).then(|| context.app.agents.state(&task, role));
            let state = state.transpose()?;
            listed.push(json!(ListedTask {
                id: task.id,
                display_id: task.display_id,
                title: task.title,
                description: task.description,
                column: column.name.clone(),
                board: board.map(str::to_owned),
                position: count(slot),
                labels: task.labels,
                agent_state: state.map(|state| agent_state_name(state).to_owned()),
            }));
        }
    }
    Ok(CommandResponse::data(Value::Array(listed)))
}
