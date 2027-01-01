//! A row for each agent of every project: `monitor-aggregator.ts` and `monitor-snapshot-sources.ts`.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use futures_util::future::join_all;
use jiff::tz::TimeZone;
use kangentic_shared_content::automations::manifest::can_task_run_automations;
use kangentic_shared_domain::browser::command_terminal_browser_owner;
use kangentic_shared_domain::command_terminal::command_terminal_display_name;
use kangentic_shared_domain::js::{first_units, round};
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::sessions::{
    is_context_occupancy_known, is_design_agent_session, is_shell_pane_session,
};
use kangentic_shared_domain::workflows::{board_ends, route_steps, task_place};
use kangentic_shared_types::{
    MonitorLastEvent, MonitorRowTrack, MonitorRowWorkflow, MonitorSessionRow, MonitorSnapshot,
    Number, Project, SessionStatus, SessionUsage, Swimlane, Task, WorkflowState,
};

use super::{ManagedSession, MonitorProjects, MonitorSessions};
use crate::error::BoardError;
use crate::js::to_iso_string;
use crate::js_date::parse_date;
use crate::outside::Clock;
use crate::shared::in_order::blocking;

/// How long a finished session keeps its row.
pub const FINISHED_WINDOW_MS: i64 = 30 * 60 * 1000;
/// How many finished sessions keep theirs.
pub const FINISHED_ROWS_MAX: usize = 50;
/// How much of a task's description a row has.
pub const DESCRIPTION_MAX_UNITS: usize = 600;

/// `buildMonitorSnapshot`. `browser_owners` are the owners of the browsers that are open. A project or a
/// session that cannot be read has no row.
///
/// # Errors
///
/// When the app is ending.
pub async fn build_monitor_snapshot(
    projects: Arc<dyn MonitorProjects>,
    sessions: Arc<dyn MonitorSessions>,
    browser_owners: HashSet<String>,
    clock: &dyn Clock,
) -> Result<MonitorSnapshot, BoardError> {
    let finished_since = clock.now_ms() - FINISHED_WINDOW_MS;
    let (running, zone) = (sessions.clone(), clock.zone());
    let mut rows = blocking(move || {
        let mut rows = Rows {
            projects: &*projects,
            sessions: &*running,
            browser_owners: &browser_owners,
            finished_since,
            zone: &zone,
            boards: HashMap::new(),
            workflows: HashMap::new(),
        }
        .read();
        cap_finished(&mut rows, &zone);
        rows
    })
    .await?;
    let peeks = join_all(rows.iter().map(|row| sessions.output_peek(&row.session_id))).await;
    for (row, peek) in rows.iter_mut().zip(peeks) {
        row.output_peek = peek.unwrap_or_default();
    }
    Ok(MonitorSnapshot {
        rows,
        generated_at: to_iso_string(clock.now_ms()).unwrap_or_default(),
    })
}

/// `ProjectLookup`
struct Board {
    project: Project,
    columns: Vec<Swimlane>,
}

/// The rows as they are read. Each project and each workflow is read once, also when that fails.
struct Rows<'app> {
    projects: &'app dyn MonitorProjects,
    sessions: &'app dyn MonitorSessions,
    browser_owners: &'app HashSet<String>,
    finished_since: i64,
    zone: &'app TimeZone,
    boards: HashMap<String, Option<Arc<Board>>>,
    workflows: HashMap<(String, String), Option<MonitorRowWorkflow>>,
}

impl Rows<'_> {
    fn read(mut self) -> Vec<MonitorSessionRow> {
        let mut rows = Vec::new();
        for session in self.sessions.list() {
            let Some(board) = self.board(&session.project_id) else {
                continue;
            };
            match self.row(&session, &board) {
                Ok(row) => rows.extend(row),
                Err(error) => tracing::error!(
                    session = session.id,
                    error = error.name(),
                    "[monitor] failed to build a session's row"
                ),
            }
        }
        rows
    }

    /// `resolveProject`
    fn board(&mut self, project_id: &str) -> Option<Arc<Board>> {
        if let Some(board) = self.boards.get(project_id) {
            return board.clone();
        }
        let read = self.projects.project(project_id).and_then(|project| {
            let Some(project) = project else {
                return Ok(None);
            };
            let columns = self.projects.columns(project_id)?;
            Ok(Some(Arc::new(Board { project, columns })))
        });
        let board = read.unwrap_or_else(|error| {
            tracing::error!(
                project = project_id,
                error = error.name(),
                "[monitor] failed to resolve a project"
            );
            None
        });
        self.boards.insert(project_id.to_owned(), board.clone());
        board
    }

    /// The workflow of a task, while it is not done.
    fn workflow(&mut self, task: &Task, project_id: &str) -> Option<MonitorRowWorkflow> {
        let workflow_id = filled(task.workflow_id.as_deref())?;
        let home = task.workflow_project_id.as_deref().unwrap_or(project_id);
        let key = (home.to_owned(), workflow_id.to_owned());
        if let Some(workflow) = self.workflows.get(&key) {
            return workflow.clone();
        }
        let read = self.projects.workflow(home, workflow_id);
        let workflow = read.unwrap_or_else(|error| {
            tracing::error!(
                workflow = workflow_id,
                project = home,
                error = error.name(),
                "[monitor] failed to read a workflow"
            );
            None
        });
        let workflow = workflow
            .filter(|workflow| workflow.state != WorkflowState::Done)
            .map(|workflow| MonitorRowWorkflow {
                id: workflow.id,
                title: workflow.title,
                color_slot: workflow.color_slot,
            });
        self.workflows.insert(key, workflow.clone());
        workflow
    }

    fn is_browser_running(&self, session: &ManagedSession) -> bool {
        if !session.transient {
            return self.browser_owners.contains(&session.task_id);
        }
        filled(session.command_terminal_slot.as_deref()).is_some_and(|slot| {
            let owner = command_terminal_browser_owner(&session.project_id, slot);
            self.browser_owners.contains(&owner)
        })
    }

    /// The row of a session, unless the Monitor does not show it.
    fn row(
        &mut self,
        session: &ManagedSession,
        board: &Board,
    ) -> Result<Option<MonitorSessionRow>, BoardError> {
        let is_workflow_agent = filled(session.workflow_id.as_deref()).is_some();
        if is_workflow_agent || is_design_agent_session(session) || is_shell_pane_session(session) {
            return Ok(None);
        }
        let task = if session.transient {
            None
        } else {
            let Some(task) = self.projects.task(&session.project_id, &session.task_id)? else {
                return Ok(None);
            };
            Some(task)
        };
        let task = task.as_ref();
        let record = self
            .projects
            .session_record(&session.project_id, &session.id)?;
        let record = record.as_ref();
        let exited_at = record.and_then(|record| record.exited_at.clone());
        if session.status == SessionStatus::Exited
            && exited_at
                .as_deref()
                .and_then(|exited_at| parse_date(exited_at, self.zone))
                .is_some_and(|exited_at| exited_at < self.finished_since)
        {
            return Ok(None);
        }
        let usage = self.sessions.usage(&session.id);
        let model = usage.as_ref().map(|usage| &usage.model);
        let model_name = model.and_then(|model| filled(Some(&model.display_name)));
        let last_event = self.sessions.last_event(&session.id);
        Ok(Some(MonitorSessionRow {
            session_id: session.id.clone(),
            project_id: session.project_id.clone(),
            project_name: board.project.name.clone(),
            task_id: session.task_id.clone(),
            task_title: task.map_or_else(|| terminal_name(session), |task| task.title.clone()),
            output_peek: Vec::new(),
            description: task
                .and_then(|task| filled(Some(&task.description)))
                .map(|description| first_units(description, DESCRIPTION_MAX_UNITS).to_owned()),
            display_id: task.map(|task| task.display_id),
            column_name: task
                .and_then(|task| {
                    board
                        .columns
                        .iter()
                        .rfind(|column| column.id == task.swimlane_id)
                })
                .map(|column| column.name.clone())
                .unwrap_or_default(),
            command_terminal_branch: session.command_terminal_branch.clone(),
            automations_disabled: task
                .is_some_and(|task| can_task_run_automations(task.automations_disabled).is_err()),
            workflow: task.and_then(|task| self.workflow(task, &session.project_id)),
            track: task.map(|task| {
                let columns = board_of_column(&board.columns, Some(&task.swimlane_id));
                MonitorRowTrack {
                    steps: route_steps(&columns, task, &HashMap::new(), None),
                    ends: Some(board_ends(&columns)),
                    place: task_place(&columns, task),
                }
            }),
            model_reported: model_name.is_some(),
            start_slow: Some(session.start_slow == Some(true)),
            start_blocked_reason: session.start_blocked_reason.clone(),
            suspended_by: session.suspended_by.clone(),
            browser_running: self.is_browser_running(session),
            priority: task.map_or(Number::ZERO, |task| task.priority),
            labels: task.map(|task| task.labels.clone()).unwrap_or_default(),
            pr_url: task.and_then(|task| task.pr_url.clone()),
            pr_number: task.and_then(|task| task.pr_number),
            pr_state: task.and_then(|task| task.pr_state.clone()),
            pr_merge_readiness: task.and_then(|task| task.pr_merge_readiness.clone()),
            agent_name: session.agent_name.clone(),
            model_display_name: model_name
                .map(str::to_owned)
                .or_else(|| record.and_then(|record| record.applied_model.clone())),
            effort: model
                .and_then(|model| model.effort.clone())
                .or_else(|| record.and_then(|record| record.applied_effort.clone())),
            permission_mode: record.and_then(|record| record.permission_mode.clone()),
            started_at: session.started_at.clone(),
            exited_at,
            status: session.status,
            activity: self.sessions.activity(&session.id),
            activity_reason: self.sessions.activity_reason(&session.id),
            last_event: last_event.map(|event| MonitorLastEvent {
                r#type: event.r#type,
                detail: event.detail,
            }),
            context_percent: usage.as_ref().and_then(context_percent),
            isolated: session.isolated_swimlane_id.is_some(),
            is_command_terminal: session.transient,
        }))
    }
}

/// A text that is there and not empty.
fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn terminal_name(session: &ManagedSession) -> String {
    let (label, slot) = (
        &session.command_terminal_label,
        &session.command_terminal_slot,
    );
    command_terminal_display_name(
        label.as_deref(),
        slot.as_deref(),
        kangentic_i18n::language(),
    )
}

/// `resolveContextPercent`. `None` while nobody knows how much the agent can hold.
fn context_percent(usage: &SessionUsage) -> Option<Number> {
    let window = &usage.context_window;
    let used = window.used_percentage.get();
    let is_known = is_context_occupancy_known(
        window.context_window_size.get(),
        window.used_tokens.get(),
        used,
    );
    // The zero turns a -0 into a 0.
    (used.is_finite() && is_known).then(|| Number::new(round(used).clamp(0.0, 100.0) + 0.0))
}

/// `capRecentlyFinished`: keeps the rows that finished last. One with no date counts as the newest.
fn cap_finished(rows: &mut Vec<MonitorSessionRow>, zone: &TimeZone) {
    let mut finished: Vec<(i64, &str)> = rows
        .iter()
        .filter(|row| row.status == SessionStatus::Exited)
        .map(|row| {
            let exited_at = filled(row.exited_at.as_deref());
            let exited_at = exited_at.and_then(|exited_at| parse_date(exited_at, zone));
            (exited_at.unwrap_or(i64::MAX), row.session_id.as_str())
        })
        .collect();
    finished.sort_by_key(|(exited_at, _)| Reverse(*exited_at));
    let surplus: HashSet<String> = finished
        .iter()
        .skip(FINISHED_ROWS_MAX)
        .map(|(_, session_id)| (*session_id).to_owned())
        .collect();
    rows.retain(|row| !surplus.contains(&row.session_id));
}
