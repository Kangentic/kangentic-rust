//! A session whose terminal ended.

use std::rc::Rc;

use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_db_repositories::{RepositoryError, SessionRepository, TaskRepository};
use kangentic_shared_domain::agent::parse_model_id;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, OrUnknown, SessionRecordStatus, SuspendedBy, ipc};
use kangentic_transition_engine::sessions::session_lifecycle::{SessionEnd, SessionRows};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

use super::AppSessions;
use super::parts::EndedRun;
use crate::app::Failure;

/// The row a run is written to.
struct EndedRecord {
    id: String,
    started_at: String,
    session_type: String,
}

/// The row of an agent's session that is not over, and whether it runs.
fn open_record_of_agent(
    database: &Connection,
    session_id: &str,
) -> rusqlite::Result<Option<(String, bool)>> {
    let query = "SELECT id, status FROM sessions WHERE agent_session_id = ? AND status IN ('running', 'queued') LIMIT 1";
    let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get::<_, String>(1)? == "running"));
    database.query_row(query, [session_id], read).optional()
}

fn last_record_of_agent(
    database: &Connection,
    session_id: &str,
) -> rusqlite::Result<Option<EndedRecord>> {
    let query = "SELECT id, started_at, session_type FROM sessions WHERE agent_session_id = ? ORDER BY started_at DESC LIMIT 1";
    let read = |row: &rusqlite::Row<'_>| {
        Ok(EndedRecord {
            id: row.get(0)?,
            started_at: row.get(1)?,
            session_type: row.get(2)?,
        })
    };
    database.query_row(query, [session_id], read).optional()
}

impl AppSessions {
    /// `exit`
    pub(super) fn exited(self: &Rc<Self>, session_id: &str, exit_code: i64, intentional: bool) {
        let parts = &self.parts;
        let project_id = parts.sessions.project_of(session_id);
        self.count_exit(session_id, exit_code, intentional);
        if !parts.windows.is_closed() {
            let values = [
                json!(session_id),
                json!(exit_code),
                json!(project_id),
                json!(intentional),
            ];
            parts.windows.broadcast(ipc::SESSION_EXIT, &values);
        }
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return;
        };
        if !intentional && let Some(session) = parts.sessions.get(session_id) {
            self.notify_startup_failure(&session, &project_id, None);
        }
        if let Err(error) = self.write_exit(session_id, exit_code, &project_id) {
            self.report("session_db_write", &*error);
        }
        if !intentional
            && parts.sessions.shell_died_before_launch(session_id)
            && let Some(session) = parts.sessions.get(session_id)
        {
            self.shell_died(session, &project_id);
        }
    }

    /// The event `session_exit`, for a session that was seen to start.
    fn count_exit(&self, session_id: &str, exit_code: i64, intentional: bool) {
        let parts = &self.parts;
        let Some(started_at) = self.starts.take(session_id) else {
            return;
        };
        let seconds = js::round((parts.timers.now_ms() - started_at) / 1000.0);
        let mut props = UmamiProps::new();
        props.insert("exitCode".to_owned(), Number::from(exit_code).into());
        props.insert("durationSeconds".to_owned(), Number::new(seconds).into());
        let agent_name = parts.sessions.agent_name(session_id);
        if let Some(agent_name) = agent_name.filter(|name| !name.is_empty()) {
            props.insert("agent".to_owned(), agent_name.into());
        }
        if let Some(usage) = parts.sessions.usage_of(session_id) {
            if !usage.model.id.is_empty() {
                let model = parse_model_id(&usage.model.id).base_id;
                props.insert("model".to_owned(), model.into());
            }
            let cost = js::round(usage.cost.total_cost_usd.get() * 10_000.0) / 10_000.0;
            props.insert("costUsd".to_owned(), Number::new(cost).into());
        }
        let tool_calls = parts.sessions.tool_calls(session_id);
        props.insert("toolCalls".to_owned(), tool_calls.into());
        props.insert("intentional".to_owned(), intentional.into());
        parts.counts.event("session_exit", props);
    }

    /// Ends the session's row, and has what the run used written down.
    fn write_exit(
        &self,
        session_id: &str,
        exit_code: i64,
        project_id: &str,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let database = parts.repos.databases.get(project_id)?;
        let stamps = &*parts.repos.stamps;
        let records = SessionRepository::new(&database, stamps);
        let is_shutting_down = parts.app.is_shutting_down();
        // A session that ends with the app goes on when the app is back.
        let end = |record_id: &str, runs: bool| -> Result<bool, RepositoryError> {
            let rows = SessionRows {
                sessions: &records,
                stamps,
            };
            if is_shutting_down && runs {
                return rows.mark_suspended(record_id, SuspendedBy::System);
            }
            let end = SessionEnd {
                exit_code: Some(Number::from(exit_code)),
                ..SessionEnd::default()
            };
            rows.mark_exited(&*parts.browser, record_id, end)
        };
        let session = parts.sessions.get(session_id);
        let mut is_written = false;
        if session.is_some()
            && let Some(record) = records.find_by_any_id(session_id)?
        {
            let runs = record.status == OrUnknown::Known(SessionRecordStatus::Running);
            is_written = end(&record.id, runs)?;
        }
        if !is_written && let Some((record_id, runs)) = open_record_of_agent(&database, session_id)?
        {
            end(&record_id, runs)?;
        }
        let ended = if session.is_some() {
            let record = records.find_by_any_id(session_id)?;
            record.map(|record| EndedRecord {
                id: record.id,
                started_at: record.started_at,
                session_type: record.session_type,
            })
        } else {
            last_record_of_agent(&database, session_id)?
        };
        let Some(ended) = ended else {
            return Ok(());
        };
        let run = EndedRun {
            project_id,
            session_id,
            record_id: &ended.id,
            started_at: &ended.started_at,
            session_type: &ended.session_type,
        };
        parts.metrics.capture(run)?;
        parts.metrics.refine_tokens(run);
        parts.metrics.refine_tool_counts(run);
        let Some(session) = session else {
            return Ok(());
        };
        if let Some(task) = TaskRepository::new(&database, stamps).get_by_id(&session.task_id)? {
            let project = parts.repos.projects.get(project_id)?;
            let path = project.as_ref().map(|project| project.path.as_str());
            let base_branch = parts.metrics.default_base_branch(path);
            parts.metrics.churn(run, &task, path, &base_branch);
        }
        Ok(())
    }
}
