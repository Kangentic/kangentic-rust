//! Everything about one column: `handleGetColumnDetail` of `analytics-commands.ts`.

use kangentic_i18n::Locale;
use kangentic_shared_content::automations::describe::{
    describe_first_message_condition_mark, text_match_rule,
};
use kangentic_shared_content::automations::filter::task_filter_to_board;
use kangentic_shared_content::automations::first_message::FirstMessageGuard;
use kangentic_shared_content::automations::manifest::{
    AUTOMATION_TRIGGERS, automation_trigger_label,
};
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutomationTrigger, ColumnAutomation, PermissionMode, SessionSpawnStrategy, SessionTarget,
    Swimlane, SwimlaneRole, TextMatchSource,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::automations::config_in_order;
use crate::board_resolver::{BoardsRead, boards_to_read};
use crate::columns::column_resolver::{columns_with_name, has_role, is_board_column, is_done};
use crate::columns::column_task_order::column_tasks_in_order;
use crate::columns::message_of;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::filled;
use crate::params::Params;
use crate::response::CommandResponse;

const TASK_LIMIT: usize = 50;

/// When a row runs, as an agent reads it.
fn guards_of(row: &ColumnAutomation) -> Vec<String> {
    let text_rule = (row.trigger == AutomationTrigger::TurnEnd)
        .then(|| text_match_rule(row.final_line.as_deref(), Locale::En))
        .flatten();
    let mut guards = Vec::new();
    match text_rule {
        Some(rule) => {
            let text = if row.text_match_source == TextMatchSource::User {
                "the user's message"
            } else {
                "the last line"
            };
            guards.push(format!("only if {text} {rule}"));
        }
        None => {
            guards.extend(
                filled(row.condition.as_ref()).map(|condition| format!("only if: {condition}")),
            );
        }
    }
    guards.extend(row.max_runs.map(|most| format!("at most {most} per task")));
    guards
}

fn automation_line(row: &ColumnAutomation) -> String {
    let guards = guards_of(row);
    let guards = if guards.is_empty() {
        String::new()
    } else {
        format!(" ({})", guards.join("; "))
    };
    let off = if row.enabled { "" } else { " [off]" };
    let number = kangentic_shared_types::Number::new(row.position.get() + 1.0);
    format!("    {number}. {} ({}){guards}{off}", row.name, row.r#type)
}

/// `get_column_detail`
pub(crate) fn get_column_detail(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(name) = params.filled("column") else {
        return decline("column name is required");
    };
    let read = boards_to_read(params, context)?;
    let database = context.database()?;
    let mut columns = context.swimlanes(&database).list_all()?;
    columns.retain(|column| read.covers(&column.id));
    let named = columns_with_name(&columns, name);
    if named.is_empty() {
        return decline(format!(
            "Column \"{name}\" not found. Available: {}",
            read.labels_of(columns.iter().filter(|column| is_board_column(column)))
        ));
    }
    // One of each board, because a name is unique there.
    let named = read.by_board(named);
    let mut details = named
        .iter()
        .filter_map(|of_board| of_board.first())
        .map(|column| describe_column(column, &read, context, &database))
        .collect::<Result<Vec<_>>>()?;
    if details.len() == 1 {
        let (message, data) = details.remove(0);
        return Ok(CommandResponse::told(message, data));
    }
    let (messages, data): (Vec<String>, Vec<Value>) = details.into_iter().unzip();
    Ok(CommandResponse::told(
        messages.join("\n\n"),
        json!({ "columns": data }),
    ))
}

/// One column as text, and as data.
fn describe_column(
    column: &Swimlane,
    read: &BoardsRead,
    context: &CommandContext,
    database: &Connection,
) -> Result<(String, Value)> {
    let swimlanes = context.swimlanes(database);
    let all_tasks = context.tasks(database);
    let tasks = if column.is_archived {
        Vec::new()
    } else {
        column_tasks_in_order(context, &all_tasks, column)?
    };
    let completed = is_done(column)
        .then(|| all_tasks.count_archived(read.board_of_done(column)))
        .transpose()?;
    let plan_exit_target = match filled(column.plan_exit_target_id.as_ref()) {
        Some(id) => swimlanes.get_by_id(id)?.map(|target| target.name),
        None => None,
    };
    let yes_or_no = |is: bool| if is { "yes" } else { "no" };
    let mut lines = vec![
        format!("Column: {}", read.column_label(&column.id, &column.name)),
        format!(
            "  Role: {}",
            column
                .role
                .as_ref()
                .map_or_else(|| "custom".to_owned(), ToString::to_string)
        ),
        format!("  Tasks: {}", tasks.len()),
        format!("  Auto-spawn: {}", yes_or_no(column.auto_spawn)),
        format!(
            "  Permission mode: {}",
            column
                .permission_mode
                .as_ref()
                .map_or_else(|| "default (inherited)".to_owned(), ToString::to_string)
        ),
        format!(
            "  Session: {}",
            if column.session_target == SessionTarget::Isolated {
                "isolated (own conversation)"
            } else {
                "main (task conversation)"
            }
        ),
        format!(
            "  On enter: {}",
            if column.session_spawn_strategy == SessionSpawnStrategy::AlwaysSpawnNew {
                "always spawn new"
            } else {
                "create or resume"
            }
        ),
        format!("  Handoff context: {}", yes_or_no(column.handoff_context)),
        format!(
            "  Agents at once: {}",
            column
                .max_agents
                .map_or_else(|| "no limit".to_owned(), |most| most.to_string())
        ),
        format!(
            "  Plan approval: {}{}",
            column.plan_approval,
            if column
                .permission_mode
                .as_ref()
                .is_some_and(|mode| *mode == PermissionMode::Plan)
            {
                ""
            } else {
                " (applies only while permission mode is plan)"
            }
        ),
    ];
    if let Some(completed) = &completed {
        lines.push(format!("  Completed: {completed}"));
    }
    if let Some(description) = filled(column.description.as_ref()) {
        lines.push(format!("  Description: {description}"));
    }
    let automations = context.automations(database).list_for_column(&column.id)?;
    let column_message = message_of(&automations);
    let levels = context.app.settings.priority_levels();
    if !has_role(column, SwimlaneRole::Todo) && !is_done(column) {
        let message = column.first_message.as_ref().map_or_else(
            || format!("default ({DEFAULT_SPAWN_PROMPT_TEMPLATE})"),
            Clone::clone,
        );
        let on = if column.first_message_enabled {
            "on"
        } else {
            "off"
        };
        lines.push(format!("  Send first message: {on}, {message}"));
        let guard = FirstMessageGuard {
            filter: column.first_message_filter.clone(),
            condition: column.first_message_condition.clone(),
        };
        if let Some(mark) = describe_first_message_condition_mark(&guard, Locale::En, &levels) {
            lines.push(format!("    {}", mark.label));
        }
    }
    if let Some(message) = filled(column_message.as_ref()) {
        lines.push(format!("  Message to agent: {message}"));
    }
    for trigger in AUTOMATION_TRIGGERS {
        let mut group: Vec<_> = automations
            .iter()
            .filter(|row| row.trigger == *trigger)
            .collect();
        if group.is_empty() {
            continue;
        }
        group.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
        lines.push(format!(
            "  {}:",
            automation_trigger_label(*trigger).english()
        ));
        lines.extend(group.into_iter().map(automation_line));
    }
    for (what, value) in [
        ("Agent override", &column.agent_override),
        ("Model override", &column.model_override),
        ("Effort override", &column.effort_override),
        ("Plan exit target", &plan_exit_target),
    ] {
        lines.extend(filled(value.as_ref()).map(|value| format!("  {what}: {value}")));
    }
    if column.is_archived {
        lines.push("  Status: archived".to_owned());
    }
    if column.is_ghost {
        lines.push("  Status: ghost (removed from config but has tasks)".to_owned());
    }
    lines.push(format!("  Color: {}", column.color));
    lines.extend(filled(column.icon.as_ref()).map(|icon| format!("  Icon: {icon}")));
    if !tasks.is_empty() {
        lines.push("  Task order (top to bottom):".to_owned());
        for (slot, task) in tasks.iter().take(TASK_LIMIT).enumerate() {
            lines.push(format!("    {slot}. #{} {}", task.display_id, task.title));
        }
        if tasks.len() > TASK_LIMIT {
            lines.push(format!(
                "    ... and {} more (use kangentic_list_tasks for the full column)",
                tasks.len() - TASK_LIMIT
            ));
        }
    }
    let task_order: Vec<Value> = tasks
        .iter()
        .enumerate()
        .map(|(slot, task)| {
            json!({ "id": task.id, "displayId": task.display_id, "title": task.title, "position": slot })
        })
        .collect();
    let rows: Vec<Value> = automations
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "name": row.name,
                "type": row.r#type,
                "trigger": row.trigger,
                "position": row.position,
                "enabled": row.enabled,
                "config": config_in_order(row),
            })
        })
        .collect();
    let first_message = column.first_message.as_deref();
    Ok((
        lines.join("\n"),
        json!({
            "id": column.id,
            "name": column.name,
            "description": column.description,
            "role": column.role,
            "taskCount": tasks.len(),
            "completedCount": completed,
            "taskOrder": task_order,
            "autoSpawn": column.auto_spawn,
            "permissionMode": column.permission_mode,
            "autoCommand": column_message,
            "automations": rows,
            "agentOverride": column.agent_override,
            "modelOverride": column.model_override,
            "effortOverride": column.effort_override,
            "handoffContext": column.handoff_context,
            "maxAgents": column.max_agents,
            "firstMessageEnabled": column.first_message_enabled,
            "firstMessage": first_message.unwrap_or(DEFAULT_SPAWN_PROMPT_TEMPLATE),
            "firstMessageFilter": task_filter_to_board(column.first_message_filter.as_ref(), &levels),
            "firstMessageCondition": column.first_message_condition,
            "sessionTarget": column.session_target,
            "sessionSpawnStrategy": column.session_spawn_strategy,
            "planExitTarget": plan_exit_target,
            "planApproval": column.plan_approval,
            "color": column.color,
            "icon": column.icon,
            "isArchived": column.is_archived,
            "isGhost": column.is_ghost,
        }),
    ))
}
