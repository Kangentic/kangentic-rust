//! The rows 0.74.0 puts in a new project database, and the repairs it makes each time it opens one.
//!
//! Most of `src/main/db/migrations/project-schema.ts` brings older data up to 0.74.0, and is not here:
//! this crate refuses older data. These passes have no such guard in the original. They run on a
//! current database on every open, because a shared board file or an older version of the app can
//! write the old values again.

use rusqlite::{Connection, params};
use serde_json::{Map, Number, Value};

use crate::schema::Schema;
use crate::stamps::Stamps;

/// A column of a new board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultSwimlane {
    pub name: &'static str,
    pub role: Option<&'static str>,
    pub color: &'static str,
    pub icon: &'static str,
    pub archived: bool,
    pub permission_mode: Option<&'static str>,
    pub auto_spawn: bool,
    pub auto_command: Option<&'static str>,
}

const COLUMN: DefaultSwimlane = DefaultSwimlane {
    name: "",
    role: None,
    color: "",
    icon: "",
    archived: false,
    permission_mode: None,
    auto_spawn: true,
    auto_command: None,
};

/// The columns of a new board, first to last.
pub const DEFAULT_SWIMLANES: [DefaultSwimlane; 7] = [
    DefaultSwimlane {
        name: "To Do",
        role: Some("todo"),
        color: "#6b7280",
        icon: "layers",
        auto_spawn: false,
        ..COLUMN
    },
    DefaultSwimlane {
        name: "Planning",
        color: "#8b5cf6",
        icon: "map",
        permission_mode: Some("plan"),
        ..COLUMN
    },
    DefaultSwimlane {
        name: "Executing",
        color: "#3b82f6",
        icon: "square-terminal",
        ..COLUMN
    },
    DefaultSwimlane {
        name: "Code Review",
        color: "#f59e0b",
        icon: "code",
        ..COLUMN
    },
    DefaultSwimlane {
        name: "Testing",
        color: "#06b6d4",
        icon: "flask-conical",
        ..COLUMN
    },
    DefaultSwimlane {
        name: "Merge",
        color: "#f97316",
        icon: "merge",
        ..COLUMN
    },
    DefaultSwimlane {
        name: "Done",
        role: Some("done"),
        color: "#10b981",
        icon: "circle-check-big",
        archived: true,
        auto_spawn: false,
        ..COLUMN
    },
];

/// The `SET` list that gives each `usage_history` row its own share of its conversation's running
/// cost and time: what it reports, less the highest an earlier session of that conversation did.
///
/// From `src/main/db/repositories/usage-history-repository.ts`, which uses it too. Import it from here.
pub const LINEAGE_DELTA_SET_SQL: &str = "
  total_cost_usd = MAX(0, COALESCE(cumulative_cost_usd, 0) - COALESCE((
    SELECT MAX(prior.cumulative_cost_usd) FROM usage_history prior
     WHERE prior.conversation_id = usage_history.conversation_id
       AND (prior.session_started_at < usage_history.session_started_at
         OR (prior.session_started_at = usage_history.session_started_at
             AND prior.session_record_id < usage_history.session_record_id))), 0)),
  total_duration_ms = CASE WHEN cumulative_duration_ms IS NULL THEN NULL ELSE
    MAX(0, cumulative_duration_ms - COALESCE((
      SELECT MAX(prior.cumulative_duration_ms) FROM usage_history prior
       WHERE prior.conversation_id = usage_history.conversation_id
         AND (prior.session_started_at < usage_history.session_started_at
           OR (prior.session_started_at = usage_history.session_started_at
               AND prior.session_record_id < usage_history.session_record_id))), 0)) END";

/// The rows of a new project database.
pub(crate) fn seed(connection: &Connection, schema: &Schema, stamps: &dyn Stamps) -> rusqlite::Result<()> {
    keep_highest_display_id(connection)?;
    seed_columns_when_none(connection, stamps)?;
    let now = stamps.now();
    let mut insert = connection.prepare("INSERT INTO schema_meta (key, value) VALUES (?1, ?2)")?;
    for key in schema.changes_made {
        insert.execute(params![key, now])?;
    }
    Ok(())
}

/// Every repair 0.74.0 makes on each open, in its order.
pub(crate) fn repair(connection: &Connection, stamps: &dyn Stamps) -> rusqlite::Result<()> {
    move_from_any_column(connection, stamps)?;
    rewrite_spawn_agent_actions(connection, migrated_spawn_agent_config)?;
    rename_old_values(connection)?;
    keep_highest_display_id(connection)?;
    rewrite_spawn_agent_actions(connection, without_claude)?;
    record_usage_when_none(connection, stamps)?;
    seed_columns_when_none(connection, stamps)?;
    record_missing_design_usage(connection, stamps)
}

/// When no move is from any column, make each explicit one so. The lowest order of each target and
/// action stays.
fn move_from_any_column(connection: &Connection, stamps: &dyn Stamps) -> rusqlite::Result<()> {
    let from_any: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM swimlane_transitions WHERE from_swimlane_id = '*')",
        [],
        |row| row.get(0),
    )?;
    if from_any {
        return Ok(());
    }
    let moves = connection
        .prepare(
            "SELECT DISTINCT to_swimlane_id, action_id, MIN(execution_order) AS execution_order
             FROM swimlane_transitions GROUP BY to_swimlane_id, action_id
             ORDER BY to_swimlane_id, execution_order",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, i64)>>>()?;
    if moves.is_empty() {
        return Ok(());
    }
    connection.execute("DELETE FROM swimlane_transitions", [])?;
    let mut insert = connection.prepare(
        "INSERT INTO swimlane_transitions (id, from_swimlane_id, to_swimlane_id, action_id, execution_order)
         VALUES (?1, '*', ?2, ?3, ?4)",
    )?;
    for (to_swimlane_id, action_id, execution_order) in moves {
        insert.execute(params![
            stamps.new_id(),
            to_swimlane_id,
            action_id,
            execution_order
        ])?;
    }
    Ok(())
}

/// Store what `rewrite` makes of each `spawn_agent` action's config. None leaves the row alone.
fn rewrite_spawn_agent_actions(
    connection: &Connection,
    rewrite: fn(&str) -> Option<String>,
) -> rusqlite::Result<()> {
    let actions = connection
        .prepare("SELECT id, config_json FROM actions WHERE type = 'spawn_agent'")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    for (id, config_json) in actions {
        if let Some(rewritten) = rewrite(&config_json) {
            connection.execute(
                "UPDATE actions SET config_json = ?1 WHERE id = ?2",
                params![rewritten, id],
            )?;
        }
    }
    Ok(())
}

/// `migrateSpawnAgentConfig`: old prompt templates become the current one, and an action's own
/// permission mode goes. None when nothing changes or the text is not a config.
fn migrated_spawn_agent_config(config_json: &str) -> Option<String> {
    const TEMPLATE: &str = "promptTemplate";
    const ATTACHMENTS: &str = "{{attachments}}";
    const OLD_DEFAULT: &str = "{{title}}{{description}}{{attachments}}";
    let mut config = parsed_object(config_json)?;
    let mut changed = config.shift_remove("permissionMode").is_some();
    let mut template = match config.get(TEMPLATE) {
        Some(Value::String(template)) => template.clone(),
        None | Some(Value::Null | Value::Bool(false)) => String::new(),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        // The original calls `includes` on it, which throws, and so skips the whole row.
        Some(_) => return None,
    };
    if !template.is_empty() {
        let before = template.clone();
        if !template.contains(ATTACHMENTS) {
            template.push_str(ATTACHMENTS);
        }
        if template == OLD_DEFAULT || template.contains("Task: {{title}}") {
            "{{task_xml}}{{attachments}}".clone_into(&mut template);
        }
        if template != before {
            changed = true;
            config.insert(TEMPLATE.to_owned(), Value::String(template));
        }
    }
    changed.then(|| Value::Object(config).to_string())
}

/// An action that names Claude would override the project's agent, so the name goes.
fn without_claude(config_json: &str) -> Option<String> {
    let mut config = parsed_object(config_json)?;
    if config.get("agent").and_then(Value::as_str) != Some("claude") {
        return None;
    }
    config.shift_remove("agent");
    Some(Value::Object(config).to_string())
}

/// The config as `JSON.parse` reads it and `JSON.stringify` writes it back.
fn parsed_object(config_json: &str) -> Option<Map<String, Value>> {
    let mut value: Value = serde_json::from_str(config_json).ok()?;
    write_whole_numbers_plain(&mut value);
    match value {
        Value::Object(config) => Some(config),
        _ => None,
    }
}

/// JavaScript has one kind of number: `1.0` is written back as `1`, and a whole number past 2^53
/// keeps only the digits that tell it from the next one. This holds for whole numbers that fit 64
/// bits. Past those, and below 0.000001, the two can differ in the form of the exponent.
fn write_whole_numbers_plain(value: &mut Value) {
    match value {
        Value::Number(number) => {
            if let Some(float) = number.as_f64()
                && float.fract() == 0.0
            {
                // Rust writes the same digits as JavaScript here, and never an exponent.
                let digits = float.to_string();
                if let Ok(whole) = digits.parse::<i64>() {
                    *number = Number::from(whole);
                } else if let Ok(whole) = digits.parse::<u64>() {
                    *number = Number::from(whole);
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(write_whole_numbers_plain),
        Value::Object(members) => members.values_mut().for_each(write_whole_numbers_plain),
        _ => {}
    }
}

/// Permission modes, column names and roles that had other names once. The order matters: `backlog`
/// becomes `todo` before every role outside the two the app knows (`SWIMLANE_ROLES`) is cleared.
fn rename_old_values(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "UPDATE swimlanes SET permission_mode = 'default' WHERE permission_mode = 'project-settings';
         UPDATE swimlanes SET permission_mode = 'default' WHERE permission_mode = 'manual';
         UPDATE swimlanes SET permission_mode = 'bypassPermissions' WHERE permission_mode = 'dangerously-skip';
         UPDATE swimlanes SET permission_mode = 'bypassPermissions' WHERE permission_mode = 'bypass-permissions';
         UPDATE sessions SET permission_mode = 'bypassPermissions' WHERE permission_mode = 'bypass-permissions';
         UPDATE sessions SET permission_mode = 'default' WHERE permission_mode = 'manual';
         UPDATE swimlanes SET name = 'To Do' WHERE role IN ('backlog', 'todo') AND name IN ('Backlog', 'Not Started');
         UPDATE swimlanes SET role = 'todo' WHERE role = 'backlog';
         UPDATE swimlanes SET role = NULL WHERE role IS NOT NULL AND role NOT IN ('todo', 'done');",
    )
}

/// The highest task number ever given, so that a deleted task's number is not given again.
fn keep_highest_display_id(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "INSERT OR IGNORE INTO project_meta (key, value)
         SELECT 'display_id_high_water', CAST(COALESCE(MAX(display_id), 0) AS TEXT) FROM tasks",
    )
}

/// Fill an empty `usage_history` from the sessions that have a cost.
///
/// Kept as 0.74.0 does it: the rows get no conversation, so two sessions of one conversation each
/// count its whole running cost.
fn record_usage_when_none(connection: &Connection, stamps: &dyn Stamps) -> rusqlite::Result<()> {
    let recorded: bool = connection.query_row("SELECT EXISTS (SELECT 1 FROM usage_history)", [], |row| {
        row.get(0)
    })?;
    if recorded {
        return Ok(());
    }
    let sessions = connection
        .prepare("SELECT id FROM sessions WHERE total_cost_usd IS NOT NULL ORDER BY rowid")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let mut insert = connection.prepare(
        "INSERT OR IGNORE INTO usage_history
           (id, session_record_id, recorded_at, session_started_at, session_type,
            total_cost_usd, total_input_tokens, total_output_tokens,
            total_duration_ms, tool_call_count, model_id, model_display_name,
            lines_added, lines_removed, files_changed, agent, effort)
         SELECT ?1, s.id, COALESCE(s.exited_at, s.suspended_at, s.started_at), s.started_at, s.session_type,
                s.total_cost_usd, COALESCE(s.total_input_tokens, 0), COALESCE(s.total_output_tokens, 0),
                s.total_duration_ms, COALESCE(s.tool_call_count, 0), s.model_id, s.model_display_name,
                COALESCE(s.lines_added, 0), COALESCE(s.lines_removed, 0), COALESCE(s.files_changed, 0),
                t.agent, s.applied_effort
           FROM sessions s LEFT JOIN tasks t ON t.id = s.task_id
          WHERE s.id = ?2",
    )?;
    for session in sessions {
        insert.execute(params![stamps.new_id(), session])?;
    }
    Ok(())
}

/// Give a board with no column the default ones. Planning leads to Executing.
fn seed_columns_when_none(connection: &Connection, stamps: &dyn Stamps) -> rusqlite::Result<()> {
    let any: bool = connection.query_row("SELECT EXISTS (SELECT 1 FROM swimlanes)", [], |row| row.get(0))?;
    if any {
        return Ok(());
    }
    let now = stamps.now();
    let ids = DEFAULT_SWIMLANES.map(|_| stamps.new_id());
    let mut insert = connection.prepare(
        "INSERT INTO swimlanes (id, name, role, position, color, icon, is_archived, permission_mode, auto_spawn, auto_command, plan_exit_target_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11)",
    )?;
    for (position, (lane, id)) in (0_i64..).zip(DEFAULT_SWIMLANES.iter().zip(&ids)) {
        insert.execute(params![
            id,
            lane.name,
            lane.role,
            position,
            lane.color,
            lane.icon,
            lane.archived,
            lane.permission_mode,
            lane.auto_spawn,
            lane.auto_command,
            now
        ])?;
    }
    let [_, planning, executing, ..] = &ids;
    connection.execute(
        "UPDATE swimlanes SET plan_exit_target_id = ?1 WHERE id = ?2",
        params![executing, planning],
    )?;
    Ok(())
}

/// Put each Design agent session that is not in `usage_history` there, then work out again what each
/// session of those conversations cost by itself. A write that failed is repaired this way.
fn record_missing_design_usage(connection: &Connection, stamps: &dyn Stamps) -> rusqlite::Result<()> {
    let missing = connection
        .prepare(
            "SELECT session_id FROM design_agent_usage d
              WHERE d.conversation_id IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM usage_history h WHERE h.session_record_id = d.session_id)",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    if missing.is_empty() {
        return Ok(());
    }
    let mut insert = connection.prepare(
        "INSERT INTO usage_history
           (id, session_record_id, recorded_at, session_started_at, session_type,
            conversation_id, cumulative_cost_usd, cumulative_duration_ms,
            total_cost_usd, total_input_tokens, total_output_tokens,
            total_duration_ms, tool_call_count, model_id, model_display_name,
            compaction_count, agent, effort)
         SELECT ?1, d.session_id, d.recorded_at, d.session_started_at, NULL,
                d.conversation_id, d.cumulative_cost_usd, d.cumulative_duration_ms,
                d.cumulative_cost_usd, d.context_input_tokens, d.context_output_tokens,
                d.cumulative_duration_ms, d.tool_call_count, d.model_id, d.model_display_name,
                d.compaction_count, d.agent, d.effort
           FROM design_agent_usage d
          WHERE d.session_id = ?2",
    )?;
    for session in missing {
        insert.execute(params![stamps.new_id(), session])?;
    }
    connection.execute_batch(&format!(
        "UPDATE usage_history SET {LINEAGE_DELTA_SET_SQL}
          WHERE conversation_id IN (SELECT conversation_id FROM design_agent_usage WHERE conversation_id IS NOT NULL)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_is_rewritten_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "spawn-agent-config") {
            let config_json: String = case.argument(0);
            case.assert_returns(&migrated_spawn_agent_config(&config_json));
        }
    }
}
