//! `metrics-snapshot-timer.ts`: writes what the running sessions have used every 45 seconds, so a crash loses little.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::TimerId;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel, is_environment_failure,
};
use kangentic_automations::app::ErrorFacts;
use kangentic_database::write_transaction;
use kangentic_db_repositories::SessionRepository;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_shared_domain::sessions::{is_design_agent_session, is_workflow_agent_session};
use kangentic_shared_types::{Session, SessionRecord, SessionRecordStatus, SessionStatus};
use rusqlite::Connection;

use crate::app::{Failure, ProjectRepos, Sessions, Timers};

/// `METRICS_SNAPSHOT_INTERVAL_MS`
pub const METRICS_SNAPSHOT_INTERVAL: Duration = Duration::from_secs(45);

/// The source of the timer's reports.
pub const METRICS_SNAPSHOT: &str = "metrics_snapshot";

/// What a session has used, written to its project's database.
pub trait UsageCaptures {
    /// `captureWorkflowAgentUsage`
    ///
    /// # Errors
    /// When it cannot be written.
    fn workflow_agent(&self, database: &Connection, session: &Session) -> Result<(), Failure>;

    /// `captureDesignAgentUsage`, which reports its own failures.
    fn design_agent(&self, database: &Connection, session: &Session);

    /// `captureSessionMetrics`, with the session's row.
    ///
    /// # Errors
    /// When it cannot be written.
    fn session(
        &self,
        database: &Connection,
        session_id: &str,
        record: &SessionRecord,
    ) -> Result<(), Failure>;
}

/// `metricsSnapshotReporter`
pub trait SnapshotReports {
    fn report(&self, error: &Caught, stage: &'static str, level: ReportLevel);
}

/// The one of [`METRICS_SNAPSHOT`].
impl SnapshotReports for ChokepointReporter {
    fn report(&self, error: &Caught, stage: &'static str, level: ReportLevel) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())]
                .into_iter()
                .collect(),
            level,
            ..ChokepointDetails::default()
        };
        Self::report(self, error, details);
    }
}

#[derive(Clone)]
pub struct MetricsSnapshotParts {
    pub timers: Rc<Timers>,
    pub sessions: Rc<dyn Sessions>,
    pub repos: ProjectRepos,
    pub captures: Rc<dyn UsageCaptures>,
    pub lag: Arc<LagMonitor>,
    pub reports: Rc<dyn SnapshotReports>,
    pub facts: Rc<dyn ErrorFacts>,
}

pub struct MetricsSnapshots {
    parts: MetricsSnapshotParts,
    timer: Cell<Option<TimerId>>,
}

impl MetricsSnapshots {
    #[must_use]
    pub const fn new(parts: MetricsSnapshotParts) -> Self {
        Self {
            parts,
            timer: Cell::new(None),
        }
    }

    /// `startMetricsSnapshotTimer`. Does nothing while it runs.
    pub fn start(&self) {
        if self.timer.get().is_some() {
            return;
        }
        let parts = self.parts.clone();
        let timers = &self.parts.timers;
        let timer = timers.every(METRICS_SNAPSHOT_INTERVAL, move || {
            parts.snapshot_running_sessions()
        });
        self.timer.set(Some(timer));
    }

    /// `stopMetricsSnapshotTimer`
    pub fn stop(&self) {
        if let Some(timer) = self.timer.take() {
            self.parts.timers.clear(timer);
        }
    }
}

impl MetricsSnapshotParts {
    fn snapshot_running_sessions(&self) {
        let mut by_project: IndexMap<String, Vec<Session>> = IndexMap::new();
        for session in self.sessions.list() {
            if session.status == SessionStatus::Running {
                let of_project = by_project.entry(session.project_id.clone()).or_default();
                of_project.push(session);
            }
        }
        for (project_id, sessions) in by_project {
            if let Err(error) = self.snapshot_project(&project_id, &sessions) {
                let error = self.facts.caught(&*error);
                let level = if is_environment_failure(&error) {
                    // Nobody sees it, and the next round writes the same.
                    ReportLevel::Warning
                } else {
                    ReportLevel::Error
                };
                self.reports.report(&error, "batch", level);
            }
        }
    }

    /// All of a project in one transaction. A session that fails stops none of the others.
    fn snapshot_project(&self, project_id: &str, sessions: &[Session]) -> Result<(), Failure> {
        let database = self.repos.databases.get(project_id)?;
        self.lag.time_sync_work("metrics-snapshot", || {
            write_transaction(&database, |database| {
                for session in sessions {
                    if let Err(error) = self.snapshot_session(database, session) {
                        let error = self.facts.caught(&*error);
                        self.reports.report(&error, "session", ReportLevel::Error);
                    }
                }
                Ok(())
            })
        })
    }

    fn snapshot_session(&self, database: &Connection, session: &Session) -> Result<(), Failure> {
        if is_workflow_agent_session(session) {
            return self.captures.workflow_agent(database, session);
        }
        if is_design_agent_session(session) {
            self.captures.design_agent(database, session);
            return Ok(());
        }
        let record =
            SessionRepository::new(database, &*self.repos.stamps).find_by_any_id(&session.id)?;
        match record.filter(|record| record.status == SessionRecordStatus::Running) {
            Some(record) => self.captures.session(database, &session.id, &record),
            None => Ok(()),
        }
    }
}

impl Drop for MetricsSnapshots {
    fn drop(&mut self) {
        self.stop();
    }
}

impl fmt::Debug for MetricsSnapshotParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MetricsSnapshotParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for MetricsSnapshots {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MetricsSnapshots")
            .finish_non_exhaustive()
    }
}
