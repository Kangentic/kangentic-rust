//! How a session's record goes from one state to the next. Each step changes the record only if it is still in
//! a state the step starts from, so of two callers one goes on.

use std::sync::Arc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::drive::viewport::Viewports;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    RepositoryError, SessionRepository, StatusChange, resolve_own_session_record,
};
use kangentic_shared_types::{Number, OrUnknown, SessionRecord, SessionRecordStatus, SuspendedBy};

use crate::main_thread::MainThread;
use crate::{given, short};

/// What a session holds in browser panes, which goes when the session ends.
pub trait BrowserHolds {
    /// Closes the pages the session opened in hidden windows.
    ///
    /// # Errors
    /// When one does not close.
    fn destroy_lanes(&self, session_id: &str) -> Result<(), Caught>;

    /// Forgets why the session opened its panes.
    fn clear_pane_reasons(&self, session_id: &str);

    /// Starts to take back the sizes and the slow networks the session gave to panes, and does not wait for it.
    fn release_overrides(&self, session_id: &str);
}

/// The browser's own record of what each session holds.
#[derive(Clone)]
pub struct BrowserPanes {
    pub main: MainThread,
    pub lanes: Arc<LaneManager>,
    pub reasons: Arc<PaneReasons>,
    pub viewports: Arc<Viewports>,
    pub throttles: Arc<Throttles>,
}

impl BrowserHolds for BrowserPanes {
    fn destroy_lanes(&self, session_id: &str) -> Result<(), Caught> {
        self.lanes.destroy_for_session(session_id);
        Ok(())
    }

    fn clear_pane_reasons(&self, session_id: &str) {
        self.reasons.clear_for_session(session_id);
    }

    fn release_overrides(&self, session_id: &str) {
        let (viewports, throttles) = (Arc::clone(&self.viewports), Arc::clone(&self.throttles));
        let session_id = session_id.to_owned();
        self.main.run(async move {
            tokio::join!(
                viewports.release_for_session(&session_id),
                throttles.release_for_session(&session_id)
            );
        });
    }
}

/// A project's sessions, while its database is held.
#[derive(Clone, Copy)]
pub struct SessionRows<'rows> {
    pub sessions: &'rows SessionRepository<'rows>,
    pub stamps: &'rows dyn Stamps,
}

/// What an end writes besides the state.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SessionEnd<'a> {
    pub exit_code: Option<Number>,
    /// `None` is now.
    pub exited_at: Option<&'a str>,
    /// Forgets the agent's conversation.
    pub clear_agent_session_id: bool,
}

/// What a start that waits for its turn is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedRecordKind {
    /// It goes on with a conversation.
    Resume,
    /// Its conversation has an id and does not exist yet.
    FreshStart,
    /// Its conversation has no id.
    Unnamed,
}

/// What becomes of a fresh start that never got its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedFreshStartFate {
    Keep,
    End,
}

#[must_use]
pub fn queued_record_kind(record: &SessionRecord) -> QueuedRecordKind {
    if given(record.agent_session_id.as_deref()).is_none() {
        QueuedRecordKind::Unnamed
    } else if given(record.agent_never_ran_at.as_deref()).is_some() {
        QueuedRecordKind::FreshStart
    } else {
        QueuedRecordKind::Resume
    }
}

impl SessionRows<'_> {
    /// Ends a session that runs or waits, and lets go of its browser panes.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_exited(
        &self,
        browser: &dyn BrowserHolds,
        record_id: &str,
        end: SessionEnd<'_>,
    ) -> Result<bool, RepositoryError> {
        let now = self.stamps.now();
        let ended = self.sessions.compare_and_update_status(
            record_id,
            &[SessionRecordStatus::Running, SessionRecordStatus::Queued],
            SessionRecordStatus::Exited,
            StatusChange {
                exit_code: end.exit_code,
                exited_at: Some(end.exited_at.unwrap_or(&now)),
                clear_agent_session_id: end.clear_agent_session_id,
                ..StatusChange::default()
            },
        )?;
        if ended {
            if let Err(error) = browser.destroy_lanes(record_id) {
                tracing::warn!(
                    "[browser-lane] Could not close lanes for session {}: {error}",
                    short(record_id)
                );
            }
            browser.clear_pane_reasons(record_id);
            browser.release_overrides(record_id);
        }
        Ok(ended)
    }

    /// Pauses a session that runs, or that ended without being asked to.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn mark_suspended(
        &self,
        record_id: &str,
        by: SuspendedBy,
    ) -> Result<bool, RepositoryError> {
        let from = [
            SessionRecordStatus::Running,
            SessionRecordStatus::Exited,
            SessionRecordStatus::Orphaned,
        ];
        self.suspend(record_id, &from, by)
    }

    /// Pauses a session that waits for its turn.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn suspend_queued(
        &self,
        record_id: &str,
        by: SuspendedBy,
    ) -> Result<bool, RepositoryError> {
        self.suspend(record_id, &[SessionRecordStatus::Queued], by)
    }

    fn suspend(
        &self,
        record_id: &str,
        from: &[SessionRecordStatus],
        by: SuspendedBy,
    ) -> Result<bool, RepositoryError> {
        let now = self.stamps.now();
        let change = StatusChange {
            suspended_at: Some(&now),
            suspended_by: Some(Some(by)),
            ..StatusChange::default()
        };
        self.sessions.compare_and_update_status(
            record_id,
            from,
            SessionRecordStatus::Suspended,
            change,
        )
    }

    /// Takes a start out of the queue: paused when it can go on later, and ended when it cannot.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn settle_queued(
        &self,
        browser: &dyn BrowserHolds,
        record: &SessionRecord,
        by: SuspendedBy,
        fresh_start: QueuedFreshStartFate,
    ) -> Result<bool, RepositoryError> {
        match queued_record_kind(record) {
            QueuedRecordKind::Resume => self.suspend_queued(&record.id, by),
            QueuedRecordKind::FreshStart if fresh_start == QueuedFreshStartFate::Keep => {
                self.suspend_queued(&record.id, by)
            }
            QueuedRecordKind::FreshStart | QueuedRecordKind::Unnamed => {
                let end = SessionEnd {
                    clear_agent_session_id: true,
                    ..SessionEnd::default()
                };
                self.mark_exited(browser, &record.id, end)
            }
        }
    }

    /// Ends a fresh start that was kept paused. One whose launch failed stays.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn end_kept_fresh_start(&self, record: &SessionRecord) -> Result<bool, RepositoryError> {
        let is_kept = record.status == OrUnknown::Known(SessionRecordStatus::Suspended)
            && given(record.launch_failed_at.as_deref()).is_none()
            && queued_record_kind(record) == QueuedRecordKind::FreshStart;
        if !is_kept {
            return Ok(false);
        }
        self.sessions.compare_and_update_status(
            &record.id,
            &[SessionRecordStatus::Suspended],
            SessionRecordStatus::Exited,
            StatusChange {
                exited_at: Some(&self.stamps.now()),
                clear_agent_session_id: true,
                ..StatusChange::default()
            },
        )
    }

    /// Ends a session that another one takes over from. One that has ended already keeps the time it did.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn retire(&self, record_id: &str) -> Result<bool, RepositoryError> {
        let exited = SessionRecordStatus::Exited;
        let ended_now = self.sessions.compare_and_update_status(
            record_id,
            &[
                SessionRecordStatus::Suspended,
                SessionRecordStatus::Orphaned,
            ],
            exited,
            StatusChange {
                exited_at: Some(&self.stamps.now()),
                ..StatusChange::default()
            },
        )?;
        if ended_now {
            return Ok(true);
        }
        self.sessions.compare_and_update_status(
            record_id,
            &[exited],
            exited,
            StatusChange::default(),
        )
    }

    /// A start that waited for its turn runs.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn promote(&self, record_id: &str) -> Result<bool, RepositoryError> {
        let promoted = self.sessions.compare_and_update_status(
            record_id,
            &[SessionRecordStatus::Queued],
            SessionRecordStatus::Running,
            StatusChange::default(),
        )?;
        if promoted {
            self.sessions.clear_agent_never_ran(record_id)?;
            self.sessions.clear_queued_marks(record_id)?;
        }
        Ok(promoted)
    }

    /// Writes the conversation the agent says it is in. Answers whether that was news.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn recover_stale_session_id(
        &self,
        session_id: &str,
        task_id: &str,
        reported: &str,
    ) -> Result<bool, RepositoryError> {
        let Some(record) = resolve_own_session_record(self.sessions, Some(session_id), task_id)?
        else {
            return Ok(false);
        };
        match record
            .agent_session_id
            .as_deref()
            .filter(|id| !id.is_empty())
        {
            Some(stored) if stored == reported => return Ok(false),
            Some(stored) => tracing::info!(
                "[SESSION_LIFECYCLE] Stale ID recovery: task {} expected agent_session_id={} but agent reported {}. Updating DB.",
                short(task_id),
                short(stored),
                short(reported)
            ),
            None => tracing::info!(
                "[SESSION_LIFECYCLE] Captured agent session ID for task {}: {}",
                short(task_id),
                short(reported)
            ),
        }
        self.sessions
            .update_agent_session_id(&record.id, reported)?;
        Ok(true)
    }
}
