//! What the app cleans up when it quits (`syncShutdownCleanup` of `shutdown.ts`), all of it within the call.
//!
//! The end of the terminals is what it is for: a terminal that nobody ended keeps the app from going away. So no step
//! before it can stop it, whatever goes wrong there.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_app_messages::session_metrics::SessionMetrics;
use kangentic_database::Stamps;
use kangentic_db_repositories::{SessionRepository, TaskRepository};
use kangentic_diagnostics::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_pty_sessions::manager::{PtyKillReport, SessionManager};
use kangentic_remote_hosts::record_host::host_of_record;
use kangentic_shared_domain::sessions::{is_design_agent_session, is_workflow_agent_session};
use kangentic_shared_types::{
    OrUnknown, Session, SessionRecord, SessionRecordStatus, SessionStatus, SuspendedBy,
};
use kangentic_transitions::session_lifecycle::{BrowserHolds, QueuedFreshStartFate, SessionRows};
use kangentic_workflow_core::app::Databases;
use rusqlite::Connection;
use serde_json::json;

use super::QuitCause;

/// Why a step failed. It ends in the log.
pub type StepError = Box<dyn std::error::Error>;

macro_rules! steps {
    ($($(#[$note:meta])* $step:ident = $name:literal,)+) => {
        /// A part of the app that ends by itself, in the order of the clean-up.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum CleanUpStep {
            $($(#[$note])* $step,)+
        }

        impl CleanUpStep {
            /// Its name in the log.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$step => $name,)+
                }
            }
        }
    };
}

steps! {
    /// Writes the project settings that are only in memory. The first, so that no other step can cost the user one.
    FlushProjectSettings = "flushProjectSettings",
    /// The timers and workers of the app: `clearPendingTimers` of `index.ts`.
    ClearPendingTimers = "clearPendingTimers",
    StopUpdaterTimers = "stopUpdaterTimers",
    StopAnnouncementTimers = "stopAnnouncementTimers",
    StopMetricsSnapshotTimer = "stopMetricsSnapshotTimer",
    StopIdleBrowserSweep = "stopIdleBrowserSweep",
    /// The timers of the accounts' usage, and a sign-in that is still open in its terminal.
    StopAccounts = "stopAccounts",
    DetachBrowserPanes = "browserPaneRegistry.detachAll",
    DestroyLanes = "destroyAllLanes",
    DestroyPopOuts = "popOutWindowManager.destroyAll",
    DisposeAnswerSessions = "answerSessionPool.disposeAll",
    StopCliRuns = "stopAllCliRuns",
    AbortSpareWorktrees = "spareWorktreePool.abortAllBuilds",
    DetachBoardConfig = "boardConfigManager.detach",
    CloseDiffWatcher = "diffWatcher.closeAll",
    CancelTerminalSubmits = "terminalSubmitScheduler.cancelAll",
    /// After the terminals: every database is closed.
    CloseDatabases = "closeAll",
}

const BEFORE_THE_SESSIONS: [CleanUpStep; 16] = [
    CleanUpStep::FlushProjectSettings,
    CleanUpStep::ClearPendingTimers,
    CleanUpStep::StopUpdaterTimers,
    CleanUpStep::StopAnnouncementTimers,
    CleanUpStep::StopMetricsSnapshotTimer,
    CleanUpStep::StopIdleBrowserSweep,
    CleanUpStep::StopAccounts,
    CleanUpStep::DetachBrowserPanes,
    CleanUpStep::DestroyLanes,
    CleanUpStep::DestroyPopOuts,
    CleanUpStep::DisposeAnswerSessions,
    CleanUpStep::StopCliRuns,
    CleanUpStep::AbortSpareWorktrees,
    CleanUpStep::DetachBoardConfig,
    CleanUpStep::CloseDiffWatcher,
    CleanUpStep::CancelTerminalSubmits,
];

/// What the clean-up asks of the app.
pub trait CleanUpApp {
    /// Runs one step. It may not wait for anything.
    ///
    /// # Errors
    /// When it fails. The next step runs all the same.
    fn run(&self, step: CleanUpStep) -> Result<(), StepError>;

    /// `recordAbandonedLaunches`: the next start reports them.
    ///
    /// # Errors
    /// When the file cannot be written.
    fn record_abandoned_launches(&self, launches: &[Tags]) -> Result<(), StepError>;

    /// `getCurrentProjectId`
    fn open_project_id(&self) -> Option<String>;

    /// `deleteProjectFromIndex`
    ///
    /// # Errors
    /// When the global database refuses.
    fn delete_project_from_index(&self, project_id: &str) -> Result<(), StepError>;
}

/// `sessionManager`, as far as the quit asks it.
pub trait EndingSessions {
    /// `listSessions`
    fn list(&self) -> Vec<Session>;

    /// `agentNeverRan`
    fn agent_never_ran(&self, session_id: &str) -> bool;

    /// `abandonedLaunchTags`
    fn abandoned_launch_tags(&self, quit_by: &str) -> Vec<Tags>;

    /// `killAll({ allowGrace })`
    fn kill_all(&self, allow_grace: bool) -> PtyKillReport;

    /// `dispose`
    fn dispose(&self);
}

impl EndingSessions for SessionManager {
    fn list(&self) -> Vec<Session> {
        self.list_sessions()
    }

    fn agent_never_ran(&self, session_id: &str) -> bool {
        self.agent_never_ran(session_id)
    }

    fn abandoned_launch_tags(&self, quit_by: &str) -> Vec<Tags> {
        self.abandoned_launch_tags(quit_by)
    }

    fn kill_all(&self, allow_grace: bool) -> PtyKillReport {
        self.kill_all(allow_grace)
    }

    fn dispose(&self) {
        self.dispose();
    }
}

/// Writes down what the sessions used so far. A failure is reported there, and stops nothing.
pub trait LastUsage {
    /// `captureSessionMetrics`
    fn capture_session(&self, session: &Session, record: &SessionRecord);

    /// `captureWorkflowAgentUsage`
    fn capture_workflow_agent(&self, session: &Session);

    /// `captureDesignAgentUsage`
    fn capture_design_agent(&self, database: &Connection, session: &Session);
}

/// The app's own.
pub struct AppUsage {
    pub metrics: Rc<SessionMetrics>,
    pub design_agents: Arc<DesignAgentUsage>,
}

impl LastUsage for AppUsage {
    fn capture_session(&self, session: &Session, record: &SessionRecord) {
        self.metrics.capture_session_metrics(
            &session.project_id,
            &session.id,
            &record.id,
            &record.started_at,
            Some(&record.session_type),
        );
    }

    fn capture_workflow_agent(&self, session: &Session) {
        self.metrics
            .capture_workflow_agent_usage(&session.project_id, session);
    }

    fn capture_design_agent(&self, database: &Connection, session: &Session) {
        self.design_agents.capture(database, session);
    }
}

pub struct CleanUpParts {
    pub app: Rc<dyn CleanUpApp>,
    pub sessions: Rc<dyn EndingSessions>,
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub browser: Rc<dyn BrowserHolds>,
    pub usage: Rc<dyn LastUsage>,
    pub quit_cause: Arc<QuitCause>,
    /// A preview, whose project goes with it.
    pub is_ephemeral: bool,
}

/// How this quit came about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanUpOptions {
    /// Someone waits for the exits of the terminals, so a young agent may get its time.
    pub allow_grace: bool,
    /// The app starts again, and a preview comes back to its project.
    pub is_restart: bool,
}

fn panic_text(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<&str>().copied();
    text.or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panic")
}

/// `runCleanupStep(name, step)`
fn run_step(name: &str, step: impl FnOnce() -> Result<(), StepError>) {
    match catch_unwind(AssertUnwindSafe(step)) {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::error!("[SHUTDOWN] cleanup:step-failed {name} {error}"),
        Err(panic) => tracing::error!("[SHUTDOWN] cleanup:step-failed {name} {}", panic_text(&*panic)),
    }
}

/// `syncShutdownCleanup(dependencies)`. Its answer is what the quit waits for.
#[must_use]
pub fn clean_up(parts: &CleanUpParts, options: CleanUpOptions) -> PtyKillReport {
    tracing::info!("[SHUTDOWN] cleanup:start");
    let CleanUpParts { app, sessions, .. } = parts;
    for step in BEFORE_THE_SESSIONS {
        run_step(step.name(), || app.run(step));
    }
    // While the rows still say that they run.
    run_step("recordAbandonedLaunches", || {
        let launches = sessions.abandoned_launch_tags(parts.quit_cause.noted().as_str());
        app.record_abandoned_launches(&launches)
    });
    // Before the terminals end, or the exit of one would be written over it.
    run_step("markSessionsSuspended", || {
        mark_sessions_suspended(parts);
        Ok(())
    });
    let ended = catch_unwind(AssertUnwindSafe(|| sessions.kill_all(options.allow_grace)));
    match &ended {
        Ok(_) => {
            run_step("sessionManager.dispose", || {
                sessions.dispose();
                Ok(())
            });
            if parts.is_ephemeral && !options.is_restart {
                run_step("deleteEphemeralProject", || {
                    match app.open_project_id().filter(|id| !id.is_empty()) {
                        Some(project_id) => app.delete_project_from_index(&project_id),
                        None => Ok(()),
                    }
                });
            }
            let last = CleanUpStep::CloseDatabases;
            run_step(last.name(), || app.run(last));
        }
        Err(panic) => tracing::error!("[APP] Shutdown error: {}", panic_text(&**panic)),
    }
    tracing::info!("[SHUTDOWN] cleanup:done");
    ended.unwrap_or_default()
}

/// Marks what runs as paused, so that the next start can go on with it.
fn mark_sessions_suspended(parts: &CleanUpParts) {
    let mut by_project: IndexMap<String, Vec<Session>> = IndexMap::new();
    for session in parts.sessions.list() {
        if matches!(session.status, SessionStatus::Running | SessionStatus::Queued) {
            by_project
                .entry(session.project_id.clone())
                .or_default()
                .push(session);
        }
    }
    for (project_id, sessions) in by_project {
        // What fails ends its own project only, and nobody hears of it: the database may be closing.
        if let Err(error) = suspend_in_project(parts, &project_id, &sessions) {
            tracing::debug!("[SHUTDOWN] The sessions of a project were not all marked: {error}");
        }
    }
}

fn suspend_in_project(parts: &CleanUpParts, project_id: &str, sessions: &[Session]) -> Result<(), StepError> {
    let database = parts.databases.get(project_id)?;
    let repository = SessionRepository::new(&database, &*parts.stamps);
    let rows = SessionRows {
        sessions: &repository,
        stamps: &*parts.stamps,
    };
    let tasks = TaskRepository::new(&database, &*parts.stamps);
    // An id of a session does not outlive the app, and a task that keeps one cannot be resumed.
    let let_go = |session: &Session| -> Result<(), StepError> {
        let change = json!({ "id": session.task_id, "session_id": null });
        tasks.update(serde_json::from_value(change)?)?;
        Ok(())
    };
    for session in sessions {
        // These two have no record. What they used has a writer of its own.
        if is_workflow_agent_session(session) {
            parts.usage.capture_workflow_agent(session);
            continue;
        }
        if is_design_agent_session(session) {
            parts.usage.capture_design_agent(&database, session);
            continue;
        }
        let Some(record) = repository.find_by_any_id(&session.id)? else {
            continue;
        };
        match record.status {
            OrUnknown::Known(SessionRecordStatus::Running) => {
                parts.usage.capture_session(session, &record);
                // The quit does not end an agent on another computer. The next start takes it back.
                if host_of_record(record.cli_target.as_deref()).is_some() {
                    continue;
                }
                rows.mark_suspended(&record.id, SuspendedBy::System)?;
                if parts.sessions.agent_never_ran(&session.id) {
                    repository.mark_agent_never_ran(&record.id)?;
                }
                let_go(session)?;
            }
            OrUnknown::Known(SessionRecordStatus::Queued) => {
                let fate = QueuedFreshStartFate::Keep;
                rows.settle_queued(&*parts.browser, &record, SuspendedBy::System, fate)?;
                let_go(session)?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "clean_up_tests.rs"]
mod tests;
