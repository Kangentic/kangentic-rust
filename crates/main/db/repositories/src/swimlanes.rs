//! A board's columns (`swimlane-repository.ts`).

use std::collections::HashMap;

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_content::automations::filter::{
    normalize_task_filter, remap_task_filter_priorities, task_filter_from_json, task_filter_to_json,
};
use kangentic_shared_content::automations::first_message::{
    normalize_first_message, normalize_first_message_condition,
};
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutoCommandMode, Number, OrUnknown, PlanApproval, SessionSpawnStrategy, SessionTarget,
    Swimlane, SwimlaneCreateInput, SwimlaneRole, SwimlaneUpdateInput,
};
use rusqlite::{Connection, params};
use serde::Deserialize;

use crate::automations::rename_automation_column_references;
use crate::error::{RepositoryError, Result, refused};
use crate::sql::{
    Row, all, at, column, column_of_all, exists, first, from_row, number_positions, run,
};

/// What only the app itself decides about a new column.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct SwimlanePlacement {
    pub id: Option<String>,
    pub is_ghost: Option<bool>,
    pub role: Option<SwimlaneRole>,
    /// `None` puts the column before Done, or last on a board with no Done column.
    pub position: Option<Number>,
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

fn first_message(message: Option<&str>) -> Option<String> {
    normalize_first_message(message, DEFAULT_SPAWN_PROMPT_TEMPLATE).map(str::to_owned)
}

fn first_message_condition(condition: Option<&str>) -> Option<String> {
    normalize_first_message_condition(condition).map(str::to_owned)
}

fn read(row: &Row<'_>) -> rusqlite::Result<Swimlane> {
    let text = |name| column::<Option<String>>(row, name);
    let filled = |name| Ok::<_, rusqlite::Error>(filled(text(name)?));
    let is_set = |name| {
        Ok::<_, rusqlite::Error>(
            column::<Option<Number>>(row, name)?.unwrap_or(Number::ZERO) != 0.0,
        )
    };
    let role: Option<OrUnknown<SwimlaneRole>> = column(row, "role")?;
    let mode: OrUnknown<AutoCommandMode> = column(row, "auto_command_mode")?;
    let first_message_enabled: Option<Number> = column(row, "first_message_enabled")?;
    let plan_approval: OrUnknown<PlanApproval> = column(row, "plan_approval")?;
    let max_agents: Option<Number> = column(row, "max_agents")?;
    from_row!(row => Swimlane {
        id, name, position, color, permission_mode, session_target, session_spawn_strategy, created_at;
        description: filled("description")?,
        role: role.and_then(|role| role.known()).map(Into::into),
        icon: filled("icon")?,
        is_archived: is_set("is_archived")?,
        is_ghost: is_set("is_ghost")?,
        auto_spawn: is_set("auto_spawn")?,
        auto_command: filled("auto_command")?,
        auto_command_mode: mode.known().unwrap_or(AutoCommandMode::Immediate).into(),
        first_message_enabled: first_message_enabled.is_none_or(|enabled| enabled != 0.0),
        first_message: first_message(text("first_message")?.as_deref()),
        first_message_filter: task_filter_from_json(text("first_message_filter")?.as_deref()),
        first_message_condition: first_message_condition(text("first_message_condition")?.as_deref()),
        plan_exit_target_id: filled("plan_exit_target_id")?,
        plan_approval: plan_approval.known().unwrap_or(PlanApproval::Manual).into(),
        agent_override: filled("agent_override")?,
        model_override: filled("model_override")?,
        effort_override: filled("effort_override")?,
        handoff_context: is_set("handoff_context")?,
        max_agents: max_agents.filter(|max| max.get() >= 1.0),
    })
}

/// Deletes a column with its automations and every mention of it. The caller has made sure it has no tasks.
///
/// # Errors
/// When a task is in the column, or `SQLite` fails.
pub fn delete_swimlane_row_with_references(connection: &Connection, id: &str) -> Result<()> {
    write_transaction(connection, |connection| {
        for sql in [
            "DELETE FROM swimlane_transitions WHERE from_swimlane_id = ?1 OR to_swimlane_id = ?1",
            "DELETE FROM column_automations WHERE swimlane_id = ?",
            "UPDATE swimlanes SET plan_exit_target_id = NULL WHERE plan_exit_target_id = ?",
            "DELETE FROM swimlanes WHERE id = ?",
        ] {
            run(connection, sql, [id])?;
        }
        Ok(())
    })
}

pub struct SwimlaneRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> SwimlaneRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self) -> Result<Vec<Swimlane>> {
        let sql = "SELECT * FROM swimlanes ORDER BY position ASC";
        Ok(all(self.connection, sql, [], read)?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<Swimlane>> {
        let sql = "SELECT * FROM swimlanes WHERE id = ?";
        Ok(first(self.connection, sql, [id], read)?)
    }

    /// # Errors
    /// When the id is taken, or `SQLite` fails.
    pub fn create(
        &self,
        input: SwimlaneCreateInput,
        placement: SwimlanePlacement,
    ) -> Result<Swimlane> {
        let created_at = self.stamps.now();
        let id = placement.id.unwrap_or_else(|| self.stamps.new_id());
        let position = match placement.position {
            Some(position) => position,
            None => self.make_room()?,
        };
        let swimlane = Swimlane {
            id,
            name: input.name,
            description: input.description.flatten(),
            role: placement.role.map(Into::into),
            position,
            color: filled(input.color).unwrap_or_else(|| "#3b82f6".to_owned()),
            icon: filled(input.icon.flatten()),
            is_archived: input.is_archived.unwrap_or_default(),
            is_ghost: placement.is_ghost.unwrap_or_default(),
            permission_mode: input.permission_mode.flatten(),
            auto_spawn: input.auto_spawn.unwrap_or(true),
            auto_command: input.auto_command.flatten(),
            auto_command_mode: input
                .auto_command_mode
                .unwrap_or_else(|| AutoCommandMode::Immediate.into()),
            first_message_enabled: input.first_message_enabled.unwrap_or(true),
            first_message: first_message(input.first_message.flatten().as_deref()),
            first_message_filter: normalize_task_filter(
                input.first_message_filter.flatten().as_ref(),
            ),
            first_message_condition: first_message_condition(
                input.first_message_condition.flatten().as_deref(),
            ),
            plan_exit_target_id: input.plan_exit_target_id.flatten(),
            plan_approval: input
                .plan_approval
                .unwrap_or_else(|| PlanApproval::Manual.into()),
            agent_override: input.agent_override.flatten(),
            model_override: input.model_override.flatten(),
            effort_override: input.effort_override.flatten(),
            handoff_context: input.handoff_context.unwrap_or_default(),
            session_target: input
                .session_target
                .unwrap_or_else(|| SessionTarget::Main.into()),
            session_spawn_strategy: input
                .session_spawn_strategy
                .unwrap_or_else(|| SessionSpawnStrategy::CreateOrResume.into()),
            max_agents: input.max_agents.flatten(),
            created_at,
        };
        let sql = "INSERT INTO swimlanes (id, role, created_at, name, description, color, position) VALUES (?, ?, ?, '', NULL, '', 0)";
        write_transaction(self.connection, |connection| {
            let role = swimlane.role.as_ref().map(OrUnknown::as_str);
            run(connection, sql, (&swimlane.id, role, &swimlane.created_at))?;
            write_columns(connection, &swimlane)
        })?;
        Ok(swimlane)
    }

    /// The place of a new column, with the ones after it moved on.
    fn make_room(&self) -> Result<Number> {
        let sql =
            "SELECT position FROM swimlanes WHERE role = 'done' ORDER BY position ASC LIMIT 1";
        let done: Option<Number> = first(self.connection, sql, [], |row| at(row, 0))?;
        if let Some(position) = done {
            let sql = "UPDATE swimlanes SET position = position + 1 WHERE position >= ?";
            run(self.connection, sql, [position.get()])?;
            return Ok(position);
        }
        let sql = "SELECT COALESCE(MAX(position), -1) + 1 FROM swimlanes";
        let last: Option<Number> = first(self.connection, sql, [], |row| at(row, 0))?;
        Ok(last.unwrap_or(Number::ZERO))
    }

    /// Changes what `input` has. A new name goes to every automation that names the column.
    ///
    /// # Errors
    /// When there is no such column, or `SQLite` fails.
    pub fn update(&self, input: SwimlaneUpdateInput) -> Result<Swimlane> {
        let Some(mut swimlane) = self.get_by_id(&input.id)? else {
            return refused(format!("Swimlane {} not found", input.id));
        };
        let old_name = swimlane.name.clone();
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(if let Some(value) = input.$field {
                    swimlane.$field = value;
                })*
            };
        }
        take!(
            name,
            description,
            color,
            icon,
            position,
            is_archived,
            is_ghost,
            permission_mode,
            auto_spawn,
            auto_command,
            auto_command_mode,
            first_message_enabled,
            plan_exit_target_id,
            plan_approval,
            agent_override,
            model_override,
            effort_override,
            handoff_context,
            session_target,
            session_spawn_strategy,
            max_agents,
        );
        if let Some(message) = input.first_message {
            swimlane.first_message = first_message(message.as_deref());
        }
        if let Some(filter) = input.first_message_filter {
            swimlane.first_message_filter = normalize_task_filter(filter.as_ref());
        }
        if let Some(condition) = input.first_message_condition {
            swimlane.first_message_condition = first_message_condition(condition.as_deref());
        }
        write_transaction(self.connection, |connection| {
            write_columns(connection, &swimlane)?;
            if old_name != swimlane.name {
                rename_automation_column_references(connection, &old_name, &swimlane.name)?;
            }
            Ok::<_, RepositoryError>(())
        })?;
        Ok(swimlane)
    }

    /// Puts the columns in the order of `ids`. To Do stays first.
    ///
    /// # Errors
    /// When To Do, or a column of the user's own, would be out of its place, or `SQLite` fails.
    pub fn reorder(&self, ids: &[String]) -> Result<()> {
        let sql = "SELECT id, role FROM swimlanes";
        let swimlanes: Vec<(String, Option<String>)> = all(self.connection, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?))
        })?;
        let to_do = swimlanes
            .iter()
            .find(|(_, role)| role.as_deref() == Some(SwimlaneRole::Todo.as_str()));
        if to_do.is_some_and(|(id, _)| ids.first() != Some(id)) {
            return refused("To Do column must remain at position 0.".to_owned());
        }
        let roles: HashMap<&String, &Option<String>> =
            swimlanes.iter().map(|(id, role)| (id, role)).collect();
        let first_role = ids.first().and_then(|id| roles.get(id)?.as_deref());
        if first_role.is_none_or(str::is_empty) {
            return refused("Custom columns cannot be at the first position.".to_owned());
        }
        write_transaction(self.connection, |connection| {
            Ok(number_positions(connection, "swimlanes", ids)?)
        })
    }

    /// # Errors
    /// When the column is To Do or Done or has tasks, or `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        if let Some(role) = self.get_by_id(id)?.and_then(|swimlane| swimlane.role) {
            return refused(format!("Cannot delete the {role} column."));
        }
        if self.has_tasks(id)? {
            return refused(
                "Cannot delete swimlane with tasks. Move or delete tasks first.".to_owned(),
            );
        }
        delete_swimlane_row_with_references(self.connection, id)
    }

    /// Gives each priority in a first message's filter the level `new_level` has for it.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remap_first_message_filter_priorities(
        &self,
        new_level: impl Fn(Number) -> Option<Number>,
    ) -> Result<()> {
        let sql =
            "SELECT id, first_message_filter FROM swimlanes WHERE first_message_filter IS NOT NULL";
        let rows: Vec<(String, String)> = all(self.connection, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?))
        })?;
        for (id, filter) in rows {
            let filter = task_filter_from_json(Some(&filter));
            let remapped = remap_task_filter_priorities(filter.as_ref(), &new_level);
            let sql = "UPDATE swimlanes SET first_message_filter = ? WHERE id = ?";
            run(
                self.connection,
                sql,
                (task_filter_to_json(remapped.as_ref()), id),
            )?;
        }
        Ok(())
    }

    /// A ghost is a column the board's file no longer has, and that still has tasks.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_ghost(&self, id: &str, is_ghost: bool) -> Result<()> {
        let sql = "UPDATE swimlanes SET is_ghost = ? WHERE id = ?";
        run(self.connection, sql, (is_ghost, id))?;
        Ok(())
    }

    /// Answers how many columns were deleted.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_empty_ghosts(&self) -> Result<usize> {
        let sql = "SELECT id FROM swimlanes WHERE is_ghost = 1";
        let ghosts: Vec<String> = column_of_all(self.connection, sql, [])?;
        let mut removed = 0;
        for ghost in &ghosts {
            if !self.has_tasks(ghost)? {
                delete_swimlane_row_with_references(self.connection, ghost)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    fn has_tasks(&self, id: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM tasks WHERE swimlane_id = ? LIMIT 1";
        Ok(exists(self.connection, sql, [id])?)
    }
}

/// Writes every column that a change can touch.
fn write_columns(connection: &Connection, swimlane: &Swimlane) -> Result<()> {
    run(
        connection,
        "UPDATE swimlanes SET name = ?, description = ?, color = ?, icon = ?, position = ?, is_archived = ?, is_ghost = ?, permission_mode = ?, auto_spawn = ?, auto_command = ?, auto_command_mode = ?, first_message_enabled = ?, first_message = ?, first_message_filter = ?, first_message_condition = ?, plan_exit_target_id = ?, plan_approval = ?, agent_override = ?, model_override = ?, effort_override = ?, handoff_context = ?, session_target = ?, session_spawn_strategy = ?, max_agents = ? WHERE id = ?",
        params![
            swimlane.name,
            swimlane.description,
            swimlane.color,
            swimlane.icon,
            swimlane.position.get(),
            swimlane.is_archived,
            swimlane.is_ghost,
            swimlane.permission_mode.as_ref().map(OrUnknown::as_str),
            swimlane.auto_spawn,
            swimlane.auto_command,
            swimlane.auto_command_mode.as_str(),
            swimlane.first_message_enabled,
            swimlane.first_message,
            task_filter_to_json(swimlane.first_message_filter.as_ref()),
            swimlane.first_message_condition,
            swimlane.plan_exit_target_id,
            swimlane.plan_approval.as_str(),
            swimlane.agent_override,
            swimlane.model_override,
            swimlane.effort_override,
            swimlane.handoff_context,
            swimlane.session_target.as_str(),
            swimlane.session_spawn_strategy.as_str(),
            swimlane.max_agents.map(Number::get),
            swimlane.id,
        ],
    )?;
    Ok(())
}
