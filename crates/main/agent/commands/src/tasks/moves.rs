//! `move_task` and `reorder_tasks`

use kangentic_automations::{resolve_move_target, route_of};
use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_domain::js::{first_units, length, to_iso_string, trim};
use kangentic_shared_domain::sessions::{
    RunGroup, anchor_to_raw_position, ids_with_task_at_anchor, run_drop_at,
};
use kangentic_shared_types::{Number, SessionTarget, Swimlane, SwimlaneRole, Task, TaskMoveInput};
use kangentic_transition_engine::sessions::session_isolation::{
    resolve_force_fresh, resolve_session_target,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{not_found, task_named};
use crate::MOVE_MESSAGE_MAX_CHARS;
use crate::app::TaskMoveOptions;
use crate::board_resolver::{OnBoard, board_id_of_task, board_to_change, board_to_move_to};
use crate::columns::column_resolver::{
    ANY_COLUMN, column_named, has_role, is_done, names_of, resolvable, role_of,
};
use crate::columns::column_task_order::{column_tasks_in_order, run_groups_for_column};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{count, to_text};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::background::start;
use crate::tasks::running_work_guard::{
    approve_running_work, needs_running_work_check, teardown_of_column,
};
use crate::tasks::task_ordering::{
    clamp_slot, compute_ids_with_task_at_slot, compute_reordered_ids, resolve_raw_position,
};

/// How many tasks an answer lists.
const REORDER_ECHO_LIMIT: usize = 25;

/// `parseSlotParam`: the place in the column that was asked for.
fn slot_of(value: Option<&Value>) -> Result<Option<f64>> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value
        .as_f64()
        .filter(|slot| slot.fract() == 0.0 && *slot >= 0.0)
    {
        Some(slot) => Ok(Some(slot)),
        None => decline(format!(
            "Invalid position \"{}\". Provide a whole number >= 0, or omit it to place the task at the end of the column.",
            to_text(Some(value))
        )),
    }
}

fn message_of(value: Option<&Value>) -> Result<Option<&str>> {
    let message = match value {
        None => return Ok(None),
        Some(Value::String(message)) => message,
        Some(_) => return decline("message must be a string."),
    };
    if trim(message).is_empty() {
        return Ok(None);
    }
    let units = length(message);
    if units > MOVE_MESSAGE_MAX_CHARS {
        return decline(format!(
            "message is {units} characters; the limit is {MOVE_MESSAGE_MAX_CHARS}."
        ));
    }
    Ok(Some(message))
}

/// A move that was asked for.
struct Move<'a> {
    context: &'a CommandContext,
    column: Swimlane,
    /// The board it goes to, for a move to another one.
    to_board: Option<OnBoard>,
    slot: Option<f64>,
    message: Option<&'a str>,
    /// The task's own agent asks.
    is_own: bool,
}

pub(crate) async fn move_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    let column_name = params.filled("column");
    let board = params
        .value("board")
        .filter(|board| board.as_str() != Some(""));
    if column_name.is_none() && board.is_none() {
        return decline("column is required");
    }
    let slot = slot_of(params.value("position"))?;
    let message = message_of(params.value("message"))?;
    let (task, own_board_id) = {
        let database = context.database()?;
        let task = task_named(&context.tasks(&database), task_id)?;
        let own_board_id = board_id_of_task(&task, context, &database)?;
        (task, own_board_id)
    };
    let is_own = context.caller.task_id.as_ref() == Some(&task.id);
    // A column is one of the task's own board unless the call names another.
    let to_board = match board {
        None => None,
        Some(board) => Some(board_to_move_to(board, context)?),
    }
    .filter(|to_board| to_board.board.id != own_board_id);
    let column = {
        let database = context.database()?;
        match (column_name, &to_board) {
            (Some(name), Some(to_board)) => {
                column_on_another_board(name, &to_board.board.id, context, &database)?
            }
            (Some(name), None) => {
                match context.column(&database, &own_board_id, Some(name), ANY_COLUMN) {
                    Ok(resolution) => resolution.swimlane,
                    Err(CommandError::Declined(_)) if is_next(name) => {
                        next_column(&task, is_own, context, &database)?
                    }
                    Err(error) => return Err(error),
                }
            }
            (None, Some(to_board)) => {
                counterpart_column(&task, &to_board.board.id, context, &database)?
            }
            (None, None) => return decline("column is required"),
        }
    };
    let wanted = Move {
        context,
        column,
        to_board,
        slot,
        message,
        is_own,
    };
    if task.swimlane_id == wanted.column.id {
        return wanted.within_column(&task);
    }
    wanted.check_workflow(&task)?;
    let from_column = {
        let database = context.database()?;
        context.swimlanes(&database).get_by_id(&task.swimlane_id)?
    };
    if let Some(teardown) = teardown_of_column(&wanted.column, from_column.as_ref())
        && needs_running_work_check(context, &task)
    {
        let refusal = approve_running_work(context, &task, &teardown, &context.project_id).await?;
        if let Some(refusal) = refusal {
            return decline(refusal);
        }
        let current = {
            let database = context.database()?;
            context.tasks(&database).get_by_id(&task.id)?
        };
        let Some(current) = current else {
            return not_found(task_id);
        };
        wanted.check_workflow(&current)?;
        return wanted.start(&current);
    }
    wanted.start(&task)
}

impl Move<'_> {
    fn check_workflow(&self, task: &Task) -> Result<()> {
        let context = self.context;
        let workflows = &context.app.workflows;
        match workflows.move_refusal(&context.project_id, task, &self.column.id, self.is_own) {
            Some(refusal) => decline(refusal),
            None => Ok(()),
        }
    }

    /// The task is in the column already, so only its place can change.
    fn within_column(&self, task: &Task) -> Result<CommandResponse> {
        let Self {
            context, column, ..
        } = self;
        if self.message.is_some() && !self.is_own {
            return decline(format!(
                "Task \"{}\" is already in {}, so there is no agent to hand the message to on arrival. To message the agent working on it, use kangentic_send_session_message.",
                task.title, column.name
            ));
        }
        let unsent = if self.message.is_some() {
            " Nothing moved, so the message was not sent."
        } else {
            ""
        };
        let Some(slot) = self.slot else {
            return Ok(CommandResponse::told(
                format!(
                    "Task \"{}\" is already in {}.{unsent}",
                    task.title, column.name
                ),
                json!({ "id": task.id, "displayId": task.display_id, "column": column.name }),
            ));
        };
        let (slot, ordered) = {
            let database = context.database()?;
            let tasks = context.tasks(&database);
            let ids: Vec<String> = tasks
                .list(Some(&column.id))?
                .into_iter()
                .map(|task| task.id)
                .collect();
            if !ids.contains(&task.id) {
                return decline(format!(
                    "Task \"{}\" (#{}) is archived, so it has no position in {}.",
                    task.title, task.display_id, column.name
                ));
            }
            let slot = clamp_slot(slot, ids.len() - 1);
            let placed = match run_groups_for_column(context, column) {
                None => {
                    let ordered = compute_ids_with_task_at_slot(&ids, &task.id, count(slot).get());
                    (slot, ordered)
                }
                Some(group_of) => {
                    let drawn = column_tasks_in_order(context, &tasks, column)?;
                    let place = drawn.iter().position(|drawn| drawn.id == task.id);
                    let others: Vec<&Task> =
                        drawn.iter().filter(|drawn| drawn.id != task.id).collect();
                    let drop = run_drop_at(&others, &group_of, slot, group_of(&task.id));
                    let ordered = if place == Some(drop.slot) {
                        ids
                    } else {
                        ids_with_task_at_anchor(&ids, &task.id, &drop.anchor)
                    };
                    (drop.slot, ordered)
                }
            };
            tasks.reorder_within_swimlane(&column.id, &placed.1)?;
            placed
        };
        context.app.task_changes.reordered(column, &ordered);
        Ok(CommandResponse::told(
            format!(
                "Moved \"{}\" (#{}) to position {slot} of {}.{unsent}",
                task.title, task.display_id, column.name
            ),
            json!({
                "id": task.id,
                "displayId": task.display_id,
                "column": column.name,
                "position": count(slot),
            }),
        ))
    }

    /// The place in the column, and the position that gives the task that place.
    fn place_in_column(&self) -> Result<(usize, Option<Number>)> {
        let Self {
            context, column, ..
        } = self;
        let database = context.database()?;
        let tasks = context.tasks(&database);
        let listed = column_tasks_in_order(context, &tasks, column)?;
        let slot = self
            .slot
            .map_or(listed.len(), |slot| clamp_slot(slot, listed.len()));
        Ok(match run_groups_for_column(context, column) {
            Some(group_of) => {
                let drop = run_drop_at(&listed, &group_of, slot, RunGroup::InLine);
                (
                    drop.slot,
                    anchor_to_raw_position(&listed, &drop.anchor, None),
                )
            }
            None => {
                let positions: Vec<Number> = listed.iter().map(|task| task.position).collect();
                let last = tasks.next_position_in_swimlane(&column.id)?;
                (
                    slot,
                    Some(resolve_raw_position(&positions, count(slot).get(), last)),
                )
            }
        })
    }

    /// Starts the move, which goes on after the answer.
    fn start(&self, task: &Task) -> Result<CommandResponse> {
        let Self {
            context, column, ..
        } = self;
        let (slot, target_position) = self.place_in_column()?;
        let caller_session_id = context
            .caller
            .session_id
            .clone()
            .filter(|id| !id.is_empty());
        let own_session_id = caller_session_id
            .clone()
            .filter(|_| self.is_own && task.session_id == caller_session_id);
        let own_session_note = own_session_note(own_session_id.is_some(), column);
        let input = TaskMoveInput {
            task_id: task.id.clone(),
            target_swimlane_id: column.id.clone(),
            target_position,
        };
        let options = TaskMoveOptions {
            message: self.message.map(str::to_owned),
            mover_is_task_agent: self.is_own,
            mover_session_id: own_session_id,
            caller_session_id,
        };
        let moving = context.app.task_changes.move_task(input, options);
        let task_id = task.id.clone();
        start(async move {
            if let Err(error) = moving.await {
                let id = first_units(&task_id, 8);
                tracing::error!("[move_task] Failed for task {id}: {error}");
            }
        });
        let place = match self.slot {
            Some(_) => format!(" at position {slot}"),
            None => String::new(),
        };
        let hand_off = if self.message.is_none() {
            String::new()
        } else if is_done(column) {
            " Done runs no agent and holds no messages, so your message is not delivered."
                .to_owned()
        } else if column.auto_spawn {
            " Its agent there gets your message once it is ready.".to_owned()
        } else {
            format!(
                " No agent runs in {}, so your message is held for the task's next agent.",
                column.name
            )
        };
        Ok(CommandResponse::told(
            format!(
                "Moving \"{}\" (#{}) to {}{}{place}.{hand_off}{own_session_note}",
                task.title,
                task.display_id,
                column.name,
                self.to_board
                    .as_ref()
                    .map_or_else(String::new, OnBoard::note)
            ),
            json!({
                "id": task.id,
                "displayId": task.display_id,
                "column": column.name,
                "position": count(slot),
            }),
        ))
    }
}

/// `ownSessionNote`: what the move does to the session that asked for it.
fn own_session_note(is_own_session: bool, column: &Swimlane) -> String {
    if !is_own_session || has_role(column, SwimlaneRole::Todo) {
        String::new()
    } else if is_done(column) || !column.auto_spawn {
        " Your session ends when this turn does.".to_owned()
    } else {
        format!(
            " If {} starts a session of its own, yours ends when this turn does.",
            column.name
        )
    }
}

fn is_next(column_name: &str) -> bool {
    trim(column_name).to_lowercase() == "next"
}

fn column_on_another_board(
    name: &str,
    board_id: &str,
    context: &CommandContext,
    database: &Connection,
) -> Result<Swimlane> {
    match context.column(database, board_id, Some(name), ANY_COLUMN) {
        Ok(resolution) => Ok(resolution.swimlane),
        Err(CommandError::Declined(refusal)) if is_next(name) => decline(format!(
            "\"next\" is a column of the task's own board, and this names another. Pass the column's name. {refusal}"
        )),
        Err(error) => Err(error),
    }
}

/// The column of another board that stands for the one a task is in: the same name, else the same role, because either
/// board's To Do or Done may have another name. Never a default one, as a board's To Do would reset a started task.
fn counterpart_column(
    task: &Task,
    board_id: &str,
    context: &CommandContext,
    database: &Connection,
) -> Result<Swimlane> {
    let swimlanes = context.swimlanes(database);
    let current = swimlanes.get_by_id(&task.swimlane_id)?;
    let columns = resolvable(swimlanes.list_for_board(board_id)?, true);
    let found = current.as_ref().and_then(|current| {
        let with_role = || {
            let role = current.role.as_ref()?;
            let mut columns = columns.iter();
            columns.find(|column| column.role.as_ref() == Some(role))
        };
        column_named(&columns, &current.name).or_else(with_role)
    });
    match found {
        Some(column) => Ok(column.clone()),
        None => decline(format!(
            "That board has no \"{}\" column, so say which one to use. Its columns: {}. The task did not move.",
            current.map_or_else(|| "matching".to_owned(), |current| current.name),
            names_of(&columns)
        )),
    }
}

/// The column after the task's own, on its route.
fn next_column(
    task: &Task,
    is_own: bool,
    context: &CommandContext,
    database: &Connection,
) -> Result<Swimlane> {
    // A task that came from another board has been in a column of that one.
    let columns = context.swimlanes(database).list_all()?;
    if is_own && let Some(refusal) = stale_next_refusal(task, &columns, context, database)? {
        return decline(refusal);
    }
    match resolve_move_target(&columns, &task.swimlane_id, None, route_of(task)) {
        Ok(next) => Ok(next),
        Err(reason) => decline(reason),
    }
}

/// `staleNextRefusal`: the task has moved on since the agent's turn began, so its "next" means another column by
/// now.
fn stale_next_refusal(
    task: &Task,
    columns: &[Swimlane],
    context: &CommandContext,
    database: &Connection,
) -> Result<Option<String>> {
    let session_id = context
        .caller
        .session_id
        .as_ref()
        .filter(|id| !id.is_empty());
    let Some(started_at) = session_id.and_then(|id| context.app.agents.turn_started_at(id)) else {
        return Ok(None);
    };
    let started_at = jiff::Timestamp::from_millisecond(started_at)
        .map_err(|error| CommandError::App(error.to_string().into()))?;
    let turn_column =
        TaskMoveRepository::new(database).column_at(&task.id, &to_iso_string(started_at))?;
    let Some(turn_column) = turn_column.filter(|id| !id.is_empty() && *id != task.swimlane_id)
    else {
        return Ok(None);
    };
    let column_with = |id: &str| columns.iter().find(|column| column.id == id);
    let name_of =
        |id: &str| column_with(id).map_or("another column", |column| column.name.as_str());
    let moved = format!(
        "#{} already moved from {} to {}",
        task.display_id,
        name_of(&turn_column),
        name_of(&task.swimlane_id)
    );
    let Some(current) = column_with(&task.swimlane_id).filter(|column| carries_session_on(column))
    else {
        return Ok(Some(format!(
            "{moved}. Your session ends when this turn does."
        )));
    };
    let next = resolve_move_target(columns, &current.id, None, route_of(task)).ok();
    let move_it = next.map(|next| format!("move it with column \"{}\"", next.name));
    let step_now = format!(
        "{moved}, so this turn is doing {}'s step now.",
        current.name
    );
    if task.workflow_id.as_ref().is_some_and(|id| !id.is_empty()) {
        let or_move_it = move_it.map_or_else(String::new, |move_it| format!(", or {move_it}"));
        return Ok(Some(format!(
            "{step_now} When that work is done, end your turn and the workflow moves it on{or_move_it}."
        )));
    }
    Ok(Some(match move_it {
        Some(move_it) => format!("{step_now} When that work is done, {move_it}."),
        None => step_now,
    }))
}

/// Whether a task that comes to this column keeps the session it had.
fn carries_session_on(column: &Swimlane) -> bool {
    let runs_no_agent = role_of(column).is_some_and(SwimlaneRole::never_auto_spawns);
    !runs_no_agent
        && column.auto_spawn
        && resolve_session_target(Some(column)) == SessionTarget::Main
        && !resolve_force_fresh(Some(column))
}

pub(crate) fn reorder_tasks(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(column_name) = params.filled("column") else {
        return decline("column is required");
    };
    let requested = params.value("taskIds").and_then(Value::as_array);
    let Some(requested) = requested.filter(|ids| !ids.is_empty()) else {
        return decline("taskIds is required and must list at least one task.");
    };
    let board = {
        let database = context.database()?;
        let first = to_text(requested.first());
        let first = task_named(&context.tasks(&database), &first)?;
        match params.value("board") {
            Some(board) => board.clone(),
            // Two boards can have a column of this name, and the first task says which one is meant.
            None => board_id_of_task(&first, context, &database)?.into(),
        }
    };
    let on_board = board_to_change(Some(&board), context, "Nothing was reordered.")?;
    let (column, ordered) = {
        let database = context.database()?;
        let tasks = context.tasks(&database);
        let board_id = &on_board.board.id;
        let found = context.column(&database, board_id, Some(column_name), ANY_COLUMN)?;
        let column = found.swimlane;
        let ids: Vec<String> = tasks
            .list(Some(&column.id))?
            .into_iter()
            .map(|task| task.id)
            .collect();
        let mut requested_ids: Vec<String> = Vec::with_capacity(requested.len());
        for id in requested {
            let id = to_text(Some(id));
            let task = task_named(&tasks, &id)?;
            let number = task.display_id;
            if !ids.contains(&task.id) {
                return decline(if task.swimlane_id == column.id {
                    format!(
                        "Task \"{id}\" (#{number}) is archived, so it has no position in {}.",
                        column.name
                    )
                } else {
                    format!(
                        "Task \"{id}\" (#{number}) is not in {}. Reordering never moves a task between columns - use kangentic_move_task for that.",
                        column.name
                    )
                });
            }
            if requested_ids.contains(&task.id) {
                return decline(format!(
                    "Task \"{id}\" (#{number}) is listed more than once in taskIds."
                ));
            }
            requested_ids.push(task.id);
        }
        let ordered = compute_reordered_ids(&ids, &requested_ids);
        tasks.reorder_within_swimlane(&column.id, &ordered)?;
        (column, ordered)
    };
    context.app.task_changes.reordered(&column, &ordered);
    let shown = {
        let database = context.database()?;
        column_tasks_in_order(context, &context.tasks(&database), &column)?
    };
    let numbers = shown.iter().take(REORDER_ECHO_LIMIT);
    let numbers: Vec<String> = numbers
        .map(|task| format!("#{}", task.display_id))
        .collect();
    let more = match shown.len().saturating_sub(REORDER_ECHO_LIMIT) {
        0 => String::new(),
        more => format!(", and {more} more"),
    };
    let order = shown.iter().enumerate().map(
        |(index, task)| json!({ "id": task.id, "displayId": task.display_id, "position": count(index) }),
    );
    let order: Value = order.collect();
    Ok(CommandResponse::told(
        format!(
            "Reordered {}. New order: {}{more}.",
            column.name,
            numbers.join(", ")
        ),
        json!({ "column": column.name, "order": order }),
    ))
}
