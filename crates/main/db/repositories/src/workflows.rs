//! A project's workflows and the plans they start from (`workflow-repository.ts`).

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_database::Stamps;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::read_run_settings;
use kangentic_shared_types::{
    Number, OrUnknown, PlanApproval, Workflow, WorkflowDraft, WorkflowDraftLink, WorkflowDraftTask,
    WorkflowReopenedTask, WorkflowState, WorkflowSupersession,
};
use rusqlite::{Connection, Params, params};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::command_terminal_history::TerminalGrid;
use crate::error::{RepositoryError, Result, as_json, refused};
use crate::js::parse_json;
use crate::outside::FailureLog;
use crate::sql::{Row, all, at, column, exists, first, from_row, run};
use crate::string_list::parse_string_list;

/// How many colors tell workflows apart.
pub const WORKFLOW_COLOR_SLOTS: u8 = 6;
pub const UNTITLED_WORKFLOW: &str = "Untitled workflow";
/// How the reason begins of a move to Done, for a task that a workflow took the place of.
pub const SUPERSEDED_MOVE_REASON_PREFIX: &str = "Superseded by ";

/// A workflow to add, with an empty plan.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowCreateInput {
    pub title: Option<String>,
    pub brief: Option<String>,
    pub source_task_id: Option<String>,
}

/// The conversation with a workflow's own agent.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowAgentConversation {
    pub agent_name: String,
    pub agent_session_id: Option<String>,
    pub cwd: String,
    pub cli_target: Option<String>,
}

pub struct WorkflowRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
    log: &'a dyn FailureLog,
}

impl<'a> WorkflowRepository<'a> {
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
    pub fn get_by_id(&self, id: &str) -> Result<Option<Workflow>> {
        let sql = "SELECT * FROM workflows WHERE id = ?";
        Ok(first(self.connection, sql, [id], |row| self.read(row))?)
    }

    /// Every workflow, the newest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_all(&self) -> Result<Vec<Workflow>> {
        let sql = "SELECT * FROM workflows ORDER BY created_at DESC, rowid DESC";
        Ok(all(self.connection, sql, [], |row| self.read(row))?)
    }

    /// The workflows that are not done, the newest first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_open(&self) -> Result<Vec<Workflow>> {
        let sql =
            "SELECT * FROM workflows WHERE state != 'done' ORDER BY created_at DESC, rowid DESC";
        Ok(all(self.connection, sql, [], |row| self.read(row))?)
    }

    /// The tasks that a workflow took the place of, and that are in Done because of it.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_supersessions(&self) -> Result<Vec<WorkflowSupersession>> {
        let sql = "
            SELECT w.source_task_id, w.id, w.title, w.color_slot
            FROM workflows w
            JOIN task_moves moves ON moves.rowid = (
              SELECT latest.rowid FROM task_moves latest
              JOIN swimlanes lane ON lane.id = latest.to_swimlane_id
              WHERE latest.task_id = w.source_task_id AND lane.role = 'done'
              ORDER BY latest.at DESC, latest.rowid DESC
              LIMIT 1
            )
            WHERE w.state != 'draft'
              AND w.started_at IS NOT NULL
              AND moves.origin = 'workflow'
              AND substr(moves.reason, 1, length(?1)) = ?1
              AND moves.at >= w.started_at
            ORDER BY w.started_at DESC, w.rowid DESC";
        let rows = all(
            self.connection,
            sql,
            [SUPERSEDED_MOVE_REASON_PREFIX],
            |row| {
                Ok(WorkflowSupersession {
                    source_task_id: at(row, 0)?,
                    workflow_id: at(row, 1)?,
                    title: at(row, 2)?,
                    color_slot: at(row, 3)?,
                })
            },
        )?;
        let mut by_source: IndexMap<String, WorkflowSupersession> = IndexMap::new();
        for row in rows {
            by_source.entry(row.source_task_id.clone()).or_insert(row);
        }
        Ok(by_source.into_values().collect())
    }

    /// Whether a workflow is running or paused.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_active(&self) -> Result<bool> {
        let sql = "SELECT 1 FROM workflows WHERE state IN ('running', 'paused') LIMIT 1";
        Ok(exists(self.connection, sql, [])?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn create(&self, input: &WorkflowCreateInput) -> Result<Workflow> {
        let now = self.stamps.now();
        let id = self.stamps.new_id();
        let empty = WorkflowDraft {
            tasks: Vec::new(),
            links: Vec::new(),
        };
        self.change(
            "INSERT INTO workflows (id, title, brief, source_task_id, state, draft_json, color_slot, revision, created_at)
             VALUES (?, ?, ?, ?, 'draft', ?, ?, 1, ?)",
            params![
                id,
                trimmed(input.title.as_deref()).unwrap_or(UNTITLED_WORKFLOW),
                input.brief,
                input.source_task_id,
                as_json(&empty)?,
                self.next_color_slot()?,
                now,
            ],
        )?;
        self.saved(&id)
    }

    /// Replaces the plan of a workflow that has not started. `expected_revision` is the one the caller read, to
    /// save nothing over a change it did not see.
    ///
    /// # Errors
    /// When there is no such workflow, it has started, it changed, its stored plan cannot be read, or `SQLite`
    /// fails.
    pub fn save_draft(
        &self,
        id: &str,
        draft: &WorkflowDraft,
        title: Option<&str>,
        expected_revision: Option<Number>,
    ) -> Result<Workflow> {
        let Some(existing) = self.get_by_id(id)? else {
            return refused(format!("Workflow {id} not found"));
        };
        if existing.state != WorkflowState::Draft {
            return refused(
                "Only a workflow that has not started has a plan to replace.".to_owned(),
            );
        }
        if expected_revision.is_some_and(|expected| expected != existing.revision) {
            return Err(RepositoryError::StaleWorkflowRevision {
                current: existing.revision,
            });
        }
        if self.stored_plan_is_unreadable(id)? {
            return refused("This workflow's saved plan could not be read, so nothing was saved over it. Delete the workflow and create a new one to plan again.".to_owned());
        }
        self.change(
            "UPDATE workflows SET title = ?, draft_json = ?, revision = revision + 1 WHERE id = ?",
            [
                trimmed(title).unwrap_or(&existing.title),
                &as_json(draft)?,
                id,
            ],
        )?;
        self.saved(id)
    }

    fn stored_plan_is_unreadable(&self, id: &str) -> Result<bool> {
        let sql = "SELECT draft_json FROM workflows WHERE id = ?";
        let stored: Option<Option<String>> = first(self.connection, sql, [id], |row| at(row, 0))?;
        Ok(stored
            .flatten()
            .is_some_and(|text| !text.is_empty() && parse_json::<Value>(&text).is_err()))
    }

    /// Stores where the plan's tasks lie on the canvas. That is no change of the plan, so the revision stays.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn write_draft_layout(&self, id: &str, draft: &WorkflowDraft) -> Result<()> {
        self.write_adopted_draft(id, draft)?;
        Ok(())
    }

    /// # Errors
    /// When the name is blank, there is no such workflow, or `SQLite` fails.
    pub fn rename(&self, id: &str, title: &str) -> Result<Workflow> {
        let Some(title) = trimmed(Some(title)) else {
            return refused("A workflow needs a name.".to_owned());
        };
        self.change(
            "UPDATE workflows SET title = ?, revision = revision + 1 WHERE id = ?",
            [title, id],
        )?;
        match self.get_by_id(id)? {
            Some(workflow) => Ok(workflow),
            None => refused(format!("Workflow {id} not found")),
        }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_started(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE workflows SET state = 'running', draft_json = NULL, started_at = ?, revision = revision + 1 WHERE id = ?",
            [&self.stamps.now(), id],
        )
    }

    /// Changes the state of a workflow that has started. `reopened_tasks` are the ones it is paused for.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_state(
        &self,
        id: &str,
        state: WorkflowState,
        reopened_tasks: Option<&[WorkflowReopenedTask]>,
    ) -> Result<()> {
        let now = self.stamps.now();
        let paused = state == WorkflowState::Paused;
        self.change(
            "UPDATE workflows SET state = ?, finished_at = ?, paused_at = ?, reopened_tasks = ?, revision = revision + 1 WHERE id = ?",
            params![
                state.as_str(),
                (state == WorkflowState::Done).then_some(&now),
                paused.then_some(&now),
                reopened_json(reopened_tasks.filter(|_| paused))?,
                id,
            ],
        )
    }

    /// Records the tasks a paused workflow is paused for.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_reopened_tasks(
        &self,
        id: &str,
        reopened_tasks: Option<&[WorkflowReopenedTask]>,
    ) -> Result<()> {
        self.change(
            "UPDATE workflows SET reopened_tasks = ? WHERE id = ? AND state = 'paused'",
            (reopened_json(reopened_tasks)?, id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn bump_revision(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE workflows SET revision = revision + 1 WHERE id = ?",
            [id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_agent_conversation(
        &self,
        id: &str,
        conversation: Option<&WorkflowAgentConversation>,
    ) -> Result<()> {
        self.change(
            "UPDATE workflows SET agent_name = ?, agent_session_id = ?, agent_cwd = ?, agent_cli_target = ? WHERE id = ?",
            (
                conversation.map(|conversation| &conversation.agent_name),
                conversation.and_then(|conversation| conversation.agent_session_id.as_ref()),
                conversation.map(|conversation| &conversation.cwd),
                conversation.and_then(|conversation| conversation.cli_target.as_ref()),
                id,
            ),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn forget_agent_session_id(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE workflows SET agent_session_id = NULL WHERE id = ?",
            [id],
        )
    }

    /// Stores a plan that the app itself changed, with no new revision. Answers whether it did: not when the
    /// workflow has started, or its stored plan cannot be read.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn write_adopted_draft(&self, id: &str, draft: &WorkflowDraft) -> Result<bool> {
        if self.stored_plan_is_unreadable(id)? {
            return Ok(false);
        }
        let sql = "UPDATE workflows SET draft_json = ? WHERE id = ? AND state = 'draft'";
        Ok(run(self.connection, sql, [&as_json(draft)?, id])? > 0)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn clear_legacy_plan_approval(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE workflows SET plan_approval = NULL WHERE id = ?",
            [id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_agent_grid(&self, id: &str, grid: TerminalGrid) -> Result<()> {
        self.change(
            "UPDATE workflows SET agent_pty_cols = ?, agent_pty_rows = ? WHERE id = ?",
            (grid.cols.get(), grid.rows.get(), id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_agent_grid(&self, id: &str) -> Result<Option<TerminalGrid>> {
        let sql = "SELECT agent_pty_cols, agent_pty_rows FROM workflows WHERE id = ?";
        let grid: Option<(Option<Number>, Option<Number>)> =
            first(self.connection, sql, [id], |row| {
                Ok((at(row, 0)?, at(row, 1)?))
            })?;
        Ok(match grid {
            Some((Some(cols), Some(rows))) => Some(TerminalGrid { cols, rows }),
            _ => None,
        })
    }

    /// Lets the workflow's agent read another project. Answers whether it could not before.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn add_agent_read_project(&self, id: &str, project_id: &str) -> Result<bool> {
        let Some(workflow) = self.get_by_id(id)? else {
            return Ok(false);
        };
        let mut project_ids = workflow.agent_read_project_ids;
        if project_ids.iter().any(|known| known == project_id) {
            return Ok(false);
        }
        project_ids.push(project_id.to_owned());
        self.change(
            "UPDATE workflows SET agent_read_project_ids = ? WHERE id = ?",
            [&as_json(&project_ids)?, id],
        )?;
        Ok(true)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        self.change("DELETE FROM workflows WHERE id = ?", [id])
    }

    /// The first color no open workflow has, or the one that was used the longest ago.
    fn next_color_slot(&self) -> Result<u8> {
        let sql = "SELECT color_slot, state, created_at FROM workflows";
        let rows: Vec<(Number, String, String)> = all(self.connection, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?, at(row, 2)?))
        })?;
        let slot_of = |slot: Number| slot.as_i64().and_then(|slot| u8::try_from(slot).ok());
        let held: HashSet<Option<u8>> = rows
            .iter()
            .filter(|(_, state, _)| state != WorkflowState::Done.as_str())
            .map(|(slot, ..)| slot_of(*slot))
            .collect();
        let mut latest_use: HashMap<Option<u8>, &str> = HashMap::new();
        for (slot, _, created_at) in &rows {
            let latest = latest_use.entry(slot_of(*slot)).or_default();
            *latest = (*latest).max(created_at);
        }
        let free = (1..=WORKFLOW_COLOR_SLOTS).find(|slot| !held.contains(&Some(*slot)));
        let oldest = || {
            (1..=WORKFLOW_COLOR_SLOTS)
                .min_by_key(|slot| latest_use.get(&Some(*slot)).copied().unwrap_or_default())
        };
        Ok(free.or_else(oldest).unwrap_or(1))
    }

    /// A workflow that was just written.
    fn saved(&self, id: &str) -> Result<Workflow> {
        self.get_by_id(id)?
            .ok_or_else(|| RepositoryError::Failed(format!("Workflow {id} was not saved")))
    }

    fn read(&self, row: &Row<'_>) -> rusqlite::Result<Workflow> {
        let text = |name| column::<Option<String>>(row, name);
        let state: OrUnknown<WorkflowState> = column(row, "state")?;
        let plan_approval: Option<OrUnknown<PlanApproval>> = column(row, "plan_approval")?;
        let reopened = text("reopened_tasks")?.filter(|_| state == WorkflowState::Paused);
        from_row!(row => Workflow {
            id, title, brief, source_task_id, color_slot, revision, created_at, started_at, finished_at,
            paused_at, agent_name, agent_session_id, agent_cwd, agent_cli_target;
            state: state.known().unwrap_or(WorkflowState::Paused).into(),
            draft: parse_draft(text("draft_json")?.as_deref(), self.log),
            reopened_tasks: parse_reopened_tasks(reopened.as_deref()),
            agent_read_project_ids: parse_string_list(text("agent_read_project_ids")?.as_deref()),
            plan_approval: plan_approval.filter(|approval| approval.known().is_some()),
        })
    }

    fn change(&self, sql: &str, values: impl Params) -> Result<()> {
        run(self.connection, sql, values)?;
        Ok(())
    }
}

fn trimmed(title: Option<&str>) -> Option<&str> {
    title.map(js::trim).filter(|title| !title.is_empty())
}

fn reopened_json(tasks: Option<&[WorkflowReopenedTask]>) -> Result<Option<String>> {
    tasks
        .filter(|tasks| !tasks.is_empty())
        .map(|tasks| as_json(&tasks))
        .transpose()
}

fn parse_reopened_tasks(raw: Option<&str>) -> Option<Vec<WorkflowReopenedTask>> {
    let entries: Vec<Value> = parse_json(raw?).ok()?;
    let tasks: Vec<WorkflowReopenedTask> = entries
        .into_iter()
        // serde also reads a struct from a list of its values.
        .filter(Value::is_object)
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect();
    (!tasks.is_empty()).then_some(tasks)
}

/// Reads a stored plan. A task or a link that is not one is left out, and a plan that is no JSON is empty and
/// goes to `log`.
#[must_use]
pub fn parse_draft(raw: Option<&str>, log: &dyn FailureLog) -> Option<WorkflowDraft> {
    let raw = raw.filter(|raw| !raw.is_empty())?;
    let stored: Value = parse_json(raw).unwrap_or_else(|error| {
        log.report(&error, "draft_parse");
        Value::Null
    });
    let entries = |name: &str| {
        let list = stored.get(name).and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Value::as_object)
    };
    Some(WorkflowDraft {
        tasks: entries("tasks").filter_map(read_draft_task).collect(),
        links: entries("links").filter_map(read_draft_link).collect(),
    })
}

fn read_draft_task(entry: &Map<String, Value>) -> Option<WorkflowDraftTask> {
    let text = |name: &str| entry.get(name).and_then(Value::as_str).map(str::to_owned);
    let filled = |name: &str| text(name).filter(|text| !text.is_empty());
    let number = |name: &str| entry.get(name).and_then(Value::as_f64).map(Number::new);
    let list = |name: &str| -> Vec<String> {
        let entries = entry
            .get(name)
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        entries
            .filter_map(|entry| entry.as_str().map(str::to_owned))
            .collect()
    };
    let settings = read_run_settings(entry);
    Some(WorkflowDraftTask {
        key: text("key")?,
        title: text("title")?,
        description: text("description").unwrap_or_default(),
        project_id: filled("project_id"),
        board_id: filled("board_id"),
        existing_task_id: filled("existing_task_id"),
        route_start_swimlane_id: filled("route_start_swimlane_id"),
        route_last_swimlane_id: filled("route_last_swimlane_id"),
        skipped_swimlane_ids: list("skipped_swimlane_ids"),
        wait_swimlane_ids: list("wait_swimlane_ids"),
        labels: list("labels"),
        priority: number("priority").unwrap_or(Number::ZERO),
        canvas_x: number("canvas_x"),
        canvas_y: number("canvas_y"),
        plan_approval: text("plan_approval")
            .map(|text| OrUnknown::from_text(&text))
            .filter(|approval| approval.known().is_some()),
        base_branch: settings.base_branch,
        use_worktree: settings.use_worktree,
        run_mode: settings.run_mode,
        profile_id: settings.profile_id,
        agent_override: settings.agent_override,
        model_override: settings.model_override,
        effort_override: settings.effort_override,
        permission_mode: settings.permission_mode,
    })
}

fn read_draft_link(entry: &Map<String, Value>) -> Option<WorkflowDraftLink> {
    let text = |name: &str| entry.get(name).and_then(Value::as_str).map(str::to_owned);
    Some(WorkflowDraftLink {
        blocker: text("blocker")?,
        blocked: text("blocked")?,
    })
}
