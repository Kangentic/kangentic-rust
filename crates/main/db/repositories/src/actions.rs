//! Actions, and which of them run when a task moves between two columns (`action-repository.ts`).

use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_types::{
    Action, ActionCreateInput, ActionType, ActionUpdateInput, SwimlaneTransition,
};
use rusqlite::Connection;

use crate::error::{RepositoryError, Result, refused};
use crate::sql::{Row, all, column, first, from_row, run};

pub struct ActionRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

fn read_action(row: &Row<'_>) -> rusqlite::Result<Action> {
    from_row!(row => Action { id, name, config_json, created_at; r#type: column(row, "type")? })
}

fn read_transition(row: &Row<'_>) -> rusqlite::Result<SwimlaneTransition> {
    from_row!(row => SwimlaneTransition { id, from_swimlane_id, to_swimlane_id, action_id, execution_order })
}

impl<'a> ActionRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self) -> Result<Vec<Action>> {
        let sql = "SELECT * FROM actions ORDER BY name ASC";
        Ok(all(self.connection, sql, [], read_action)?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<Action>> {
        let sql = "SELECT * FROM actions WHERE id = ?";
        Ok(first(self.connection, sql, [id], read_action)?)
    }

    /// Makes an action, with a new id unless one is given.
    ///
    /// # Errors
    /// When `SQLite` fails, or the id is taken.
    pub fn create(&self, input: &ActionCreateInput, id: Option<&str>) -> Result<Action> {
        let created_at = self.stamps.now();
        let action = Action {
            id: id.map_or_else(|| self.stamps.new_id(), str::to_owned),
            name: input.name.clone(),
            r#type: input.r#type.clone(),
            config_json: input.config_json.clone(),
            created_at,
        };
        run(
            self.connection,
            "INSERT INTO actions (id, name, type, config_json, created_at) VALUES (?, ?, ?, ?, ?)",
            (
                &action.id,
                &action.name,
                action.r#type.as_str(),
                &action.config_json,
                &action.created_at,
            ),
        )?;
        Ok(action)
    }

    /// # Errors
    /// When there is no such action, or `SQLite` fails.
    pub fn update(&self, input: &ActionUpdateInput) -> Result<Action> {
        let Some(mut action) = self.get_by_id(&input.id)? else {
            return refused(format!("Action {} not found", input.id));
        };
        if let Some(name) = &input.name {
            action.name.clone_from(name);
        }
        if let Some(kind) = &input.r#type {
            action.r#type = kind.clone();
        }
        if let Some(config_json) = &input.config_json {
            action.config_json.clone_from(config_json);
        }
        run(
            self.connection,
            "UPDATE actions SET name = ?, type = ?, config_json = ? WHERE id = ?",
            (
                &action.name,
                action.r#type.as_str(),
                &action.config_json,
                &action.id,
            ),
        )?;
        Ok(action)
    }

    /// Deletes the action and every transition that runs it. Not one transaction, as in the original.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        run(
            self.connection,
            "DELETE FROM swimlane_transitions WHERE action_id = ?",
            [id],
        )?;
        run(self.connection, "DELETE FROM actions WHERE id = ?", [id])?;
        Ok(())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_transitions(&self) -> Result<Vec<SwimlaneTransition>> {
        let sql = "SELECT * FROM swimlane_transitions ORDER BY from_swimlane_id, to_swimlane_id, execution_order";
        Ok(all(self.connection, sql, [], read_transition)?)
    }

    /// The actions of a move, in order. Those of this very pair win over those from any column (`*`).
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_transitions_for(
        &self,
        from_id: &str,
        to_id: &str,
    ) -> Result<Vec<SwimlaneTransition>> {
        let exact = all(
            self.connection,
            "SELECT * FROM swimlane_transitions WHERE from_swimlane_id = ? AND to_swimlane_id = ? ORDER BY execution_order",
            [from_id, to_id],
            read_transition,
        )?;
        if !exact.is_empty() {
            return Ok(exact);
        }
        Ok(all(
            self.connection,
            "SELECT * FROM swimlane_transitions WHERE from_swimlane_id = '*' AND to_swimlane_id = ? ORDER BY execution_order",
            [to_id],
            read_transition,
        )?)
    }

    /// The columns that a move into starts an agent, each once.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_agent_swimlane_ids(&self) -> Result<Vec<String>> {
        let actions = self.list()?;
        let mut ids: Vec<String> = Vec::new();
        for transition in self.list_transitions()? {
            let starts_agent = actions.iter().any(|action| {
                action.id == transition.action_id && action.r#type == ActionType::SpawnAgent
            });
            if starts_agent && !ids.contains(&transition.to_swimlane_id) {
                ids.push(transition.to_swimlane_id);
            }
        }
        Ok(ids)
    }

    /// Replaces the actions of a move with these, in this order.
    ///
    /// # Errors
    /// When an action or the target column is not there, or `SQLite` fails. Nothing is changed then.
    pub fn set_transitions(&self, from_id: &str, to_id: &str, action_ids: &[String]) -> Result<()> {
        write_transaction(self.connection, |connection| {
            run(
                connection,
                "DELETE FROM swimlane_transitions WHERE from_swimlane_id = ? AND to_swimlane_id = ?",
                [from_id, to_id],
            )?;
            for (order, action_id) in (0_i64..).zip(action_ids) {
                run(
                    connection,
                    "INSERT INTO swimlane_transitions (id, from_swimlane_id, to_swimlane_id, action_id, execution_order) VALUES (?, ?, ?, ?, ?)",
                    (self.stamps.new_id(), from_id, to_id, action_id, order),
                )?;
            }
            Ok::<_, RepositoryError>(())
        })
    }
}
