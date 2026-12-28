//! `usage-stats.ts`: the numbers of the Usage page.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_domain::sessions::{
    is_command_terminal_session, is_design_agent_session, is_shell_pane_session,
};
use kangentic_shared_types::{
    LiveSessionRow, Number, Session, SessionStatus, SessionUsage, UsageCustomWindow,
    UsageDashboardStats, UsageDayDrill, UsageStatsScope, UsageTimePeriod,
};
use kangentic_usage_stats::{UsageStatsHost, UsageStatsRequest, UsageStatsService};

use crate::app::Failure;

/// What the sessions that run have used so far.
pub trait LiveUsage {
    /// `listSessions`
    fn sessions(&self) -> Vec<Session>;

    /// `getUsageCacheForProject`, or `getUsageCache` for every project.
    fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage>;

    /// `getToolCallCount`
    fn tool_call_count(&self, session_id: &str) -> Number;

    /// `getSessionAgentName`
    fn agent_name(&self, session_id: &str) -> Option<String>;
}

impl LiveUsage for SessionManager {
    fn sessions(&self) -> Vec<Session> {
        self.list_sessions()
    }

    fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage> {
        let usage = self.usage_cache();
        match project_id {
            Some(project_id) => self.of_project(usage, project_id),
            None => usage,
        }
    }

    fn tool_call_count(&self, session_id: &str) -> Number {
        self.telemetry().tool_call_count(session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        Self::sessions(self).session_agent_name(session_id)
    }
}

/// `usageStatsService`
pub trait DashboardStats {
    /// `getDashboardStats`
    fn read(
        &self,
        request: UsageStatsRequest,
    ) -> LocalBoxFuture<'_, Result<UsageDashboardStats, Failure>>;
}

impl<Host: UsageStatsHost> DashboardStats for UsageStatsService<Host> {
    fn read(
        &self,
        request: UsageStatsRequest,
    ) -> LocalBoxFuture<'_, Result<UsageDashboardStats, Failure>> {
        Box::pin(async move { Ok(self.dashboard_stats(&request).await?) })
    }
}

/// `registerUsageStatsHandlers`
#[derive(Clone)]
pub struct UsageStatsMessages {
    pub sessions: Rc<dyn LiveUsage>,
    pub stats: Rc<dyn DashboardStats>,
}

impl UsageStatsMessages {
    /// `buildLiveSessionRows`: the sessions whose use is not in a database yet.
    fn live_sessions(&self, scope: &UsageStatsScope) -> Vec<LiveSessionRow> {
        let project_id = match scope {
            UsageStatsScope::Project { project_id } => Some(project_id.as_str()),
            UsageStatsScope::All => None,
        };
        let usage = self.sessions.usage(project_id);
        let sessions = self.sessions.sessions().into_iter();
        let counted = sessions.filter(|session| {
            matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            ) && !is_command_terminal_session(session)
                && !is_shell_pane_session(session)
                && !is_design_agent_session(session)
                && project_id.is_none_or(|project_id| session.project_id == project_id)
        });
        counted
            .map(|session| self.live_row(session, &usage))
            .collect()
    }

    fn live_row(&self, session: Session, usage: &IndexMap<String, SessionUsage>) -> LiveSessionRow {
        let usage = usage.get(&session.id);
        LiveSessionRow {
            input_tokens: usage.map_or(Number::ZERO, |usage| {
                usage.context_window.total_input_tokens
            }),
            output_tokens: usage.map_or(Number::ZERO, |usage| {
                usage.context_window.total_output_tokens
            }),
            cost_usd: usage.map_or(Number::ZERO, |usage| usage.cost.total_cost_usd),
            total_duration_ms: usage.map(|usage| usage.cost.total_duration_ms),
            tool_call_count: self.sessions.tool_call_count(&session.id),
            model_id: usage.map(|usage| usage.model.id.clone()),
            model_display_name: usage.map(|usage| usage.model.display_name.clone()),
            agent: self.sessions.agent_name(&session.id),
            effort: usage.and_then(|usage| usage.model.effort.clone()),
            session_record_id: session.id,
            project_id: session.project_id,
            started_at_iso: session.started_at,
        }
    }

    /// `IPC.USAGE_GET_DASHBOARD_STATS`. One day and a chosen time have no sessions that still run in them.
    ///
    /// # Errors
    /// When the projects cannot be read, or a time is no time.
    pub async fn dashboard_stats(
        &self,
        scope: UsageStatsScope,
        period: UsageTimePeriod,
        drill: Option<UsageDayDrill>,
        custom_window: Option<UsageCustomWindow>,
    ) -> Result<UsageDashboardStats, Failure> {
        let live_sessions = if drill.is_none() && custom_window.is_none() {
            self.live_sessions(&scope)
        } else {
            Vec::new()
        };
        let request = UsageStatsRequest {
            scope,
            period,
            drill,
            custom_window,
            live_sessions,
        };
        self.stats.read(request).await
    }
}

impl fmt::Debug for UsageStatsMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UsageStatsMessages")
            .finish_non_exhaustive()
    }
}
