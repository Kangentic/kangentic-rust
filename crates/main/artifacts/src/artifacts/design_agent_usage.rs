//! What a Design agent's session cost. A capture is written as the session goes and as it ends, and each
//! one replaces the session's last.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    DesignAgentUsageRepository, RecordDesignAgentUsageInput, RecordSessionUsageInput,
    UsageHistoryRepository,
};
use kangentic_shared_types::{Number, Session, SessionUsage};
use rusqlite::Connection;

use super::design_agent_conversation::report_stage;
use super::outside::{Agents, DesignerSessions};
use crate::lock;
use kangentic_app_access::{PartError, ProjectDatabases};

const STAGE: &str = "usage_capture";

pub struct DesignAgentUsage {
    sessions: Arc<dyn DesignerSessions>,
    agents: Arc<dyn Agents>,
    databases: Arc<dyn ProjectDatabases>,
    reporter: Arc<ChokepointReporter>,
    /// The effort each session was started with, for an agent that does not say what it runs at.
    started_effort: Mutex<HashMap<String, Option<String>>>,
}

/// What the session manager says of a session.
struct Reading {
    usage: SessionUsage,
    task_id: String,
    agent: Option<String>,
    tool_call_count: Number,
    compaction_count: Number,
}

impl DesignAgentUsage {
    /// `reporter` is the one of [`REPORT_SOURCE`](super::design_agent_conversation::REPORT_SOURCE).
    #[must_use]
    pub fn new(
        sessions: Arc<dyn DesignerSessions>,
        agents: Arc<dyn Agents>,
        databases: Arc<dyn ProjectDatabases>,
        reporter: Arc<ChokepointReporter>,
    ) -> Self {
        Self {
            sessions,
            agents,
            databases,
            reporter,
            started_effort: Mutex::default(),
        }
    }

    /// `recordDesignAgentEffort(sessionId, effort)`
    pub fn record_effort(&self, session_id: &str, effort: Option<String>) {
        lock(&self.started_effort).insert(session_id.to_owned(), effort);
    }

    /// `forgetDesignAgentEffort(sessionId)`
    pub fn forget_effort(&self, session_id: &str) {
        lock(&self.started_effort).remove(session_id);
    }

    /// `captureDesignAgentUsage(sessionManager, repos, session)`. A failure is reported, and stops nothing.
    pub fn capture(&self, connection: &Connection, session: &Session) {
        let Some(reading) = self.read(session) else {
            return;
        };
        if let Err(error) = self.write(connection, session, &reading) {
            report_stage(&self.reporter, &error, STAGE);
        }
    }

    /// `captureDesignAgentUsageInProject(sessionManager, session)`: for a caller that holds no database.
    pub fn capture_in_project(&self, session: &Session) {
        // Before the database is taken: the thread that answers may be waiting for it.
        let Some(reading) = self.read(session) else {
            return;
        };
        let capture = |connection: &Connection| self.write(connection, session, &reading);
        if let Err(error) = self.databases.in_existing(&session.project_id, capture) {
            report_stage(&self.reporter, &error, STAGE);
        }
    }

    /// `None` for a session that used nothing, or is no Design agent's.
    fn read(&self, session: &Session) -> Option<Reading> {
        let task_id = session.design_agent_for.clone().flatten();
        Some(Reading {
            usage: self.sessions.usage(&session.id)?,
            task_id: task_id.filter(|id| !id.is_empty())?,
            agent: self.sessions.agent_name(&session.id),
            tool_call_count: self.sessions.tool_call_count(&session.id),
            compaction_count: self.sessions.compaction_count(&session.id),
        })
    }

    fn write(
        &self,
        connection: &Connection,
        session: &Session,
        reading: &Reading,
    ) -> Result<(), PartError> {
        let Reading { usage, agent, .. } = reading;
        let (tool_call_count, compaction_count) =
            (reading.tool_call_count, reading.compaction_count);
        let started_effort = || {
            lock(&self.started_effort)
                .get(&session.id)
                .cloned()
                .flatten()
        };
        let effort = usage.model.effort.clone().or_else(started_effort);
        DesignAgentUsageRepository::new(connection, &SystemStamps).record(
            &RecordDesignAgentUsageInput {
                session_id: session.id.clone(),
                task_id: reading.task_id.clone(),
                conversation_id: session.agent_session_id.clone(),
                agent: agent.clone(),
                model_id: Some(usage.model.id.clone()),
                model_display_name: Some(usage.model.display_name.clone()),
                effort: effort.clone(),
                session_started_at: session.started_at.clone(),
                cumulative_cost_usd: usage.cost.total_cost_usd,
                cumulative_duration_ms: Some(usage.cost.total_duration_ms),
                context_input_tokens: usage.context_window.total_input_tokens,
                context_output_tokens: usage.context_window.total_output_tokens,
                tool_call_count,
                compaction_count,
            },
        )?;
        // With no conversation the ledger would book the whole of it again.
        let Some(conversation_id) = session.agent_session_id.clone().filter(|id| !id.is_empty())
        else {
            return Ok(());
        };
        let adapter = agent.as_deref().and_then(|name| self.agents.get(name));
        let ledger = UsageHistoryRepository::new(connection, &SystemStamps);
        ledger.record_session_usage(&RecordSessionUsageInput {
            session_record_id: session.id.clone(),
            session_started_at: session.started_at.clone(),
            session_type: adapter.map(|adapter| adapter.session_type()),
            conversation_id: Some(conversation_id),
            cumulative_cost_usd: usage.cost.total_cost_usd,
            total_input_tokens: usage.context_window.total_input_tokens,
            total_output_tokens: usage.context_window.total_output_tokens,
            cumulative_duration_ms: Some(usage.cost.total_duration_ms),
            tool_call_count,
            model_id: Some(usage.model.id.clone()),
            model_display_name: Some(usage.model.display_name.clone()),
            compaction_count,
            agent: agent.clone(),
            effort,
        })?;
        Ok(())
    }
}
