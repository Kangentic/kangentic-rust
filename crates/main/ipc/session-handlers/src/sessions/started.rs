//! A session that starts, and one that is gone.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, OnboardingMilestone};
use kangentic_db_repositories::resolve_own_session_record;
use kangentic_shared_types::{Session, SessionStatus, ipc};
use kangentic_transition_engine::sessions::session_lifecycle::SessionRows;
use serde_json::json;

use super::AppSessions;
use crate::app::Failure;

/// The starts that were counted.
#[derive(Default)]
pub(super) struct Starts {
    /// When each session began to run, in milliseconds since 1970.
    pub(super) times: RefCell<HashMap<String, f64>>,
    counted: RefCell<HashSet<String>>,
}

impl Starts {
    /// When the session began to run. It counts as a new one from here on.
    pub(super) fn take(&self, session_id: &str) -> Option<f64> {
        let time = self.times.borrow_mut().remove(session_id)?;
        self.counted.borrow_mut().remove(session_id);
        Some(time)
    }
}

impl AppSessions {
    /// `session-changed`
    pub(super) fn session_changed(&self, session_id: &str, session: &Session) {
        let parts = &self.parts;
        if session.status == SessionStatus::Running {
            let now = parts.timers.now_ms();
            let mut times = self.starts.times.borrow_mut();
            times.entry(session_id.to_owned()).or_insert(now);
            drop(times);
            if self
                .starts
                .counted
                .borrow_mut()
                .insert(session_id.to_owned())
            {
                self.count_start(session_id, session);
            }
            if let Some(project_id) = self.project_of(session_id)
                && let Err(error) = self.promote(session_id, &project_id)
            {
                self.report("session_db_write", &*error);
            }
        }
        if !parts.windows.is_closed() {
            let values = [json!(session_id), json!(session), json!(session.project_id)];
            parts.windows.broadcast(ipc::SESSION_STATUS, &values);
        }
    }

    /// The event `session_spawn`. An agent that has no name is not counted, now or later.
    fn count_start(&self, session_id: &str, session: &Session) {
        let parts = &self.parts;
        let agent_name = parts.sessions.agent_name(session_id);
        let Some(agent_name) = agent_name.filter(|name| !name.is_empty()) else {
            return;
        };
        let is_transient = session.transient == Some(true);
        let mut props = UmamiProps::new();
        props.insert("agent".to_owned(), agent_name.into());
        props.insert("isTransient".to_owned(), is_transient.into());
        if let Some(mode) = parts.sessions.permission_mode(session_id)
            && !mode.as_str().is_empty()
        {
            props.insert("permissionMode".to_owned(), mode.as_str().into());
        }
        // A database that cannot be read leaves the event without this.
        if let Ok(Some(has_worktree)) = self.count_task(session_id, session) {
            props.insert("worktree".to_owned(), has_worktree.into());
        }
        parts.counts.event("session_spawn", props);
        if !is_transient {
            parts.counts.milestone(OnboardingMilestone::FirstSpawn);
        }
    }

    /// Counts what the session's task uses, and says whether it has a worktree.
    fn count_task(&self, session_id: &str, session: &Session) -> Result<Option<bool>, Failure> {
        let parts = &self.parts;
        if parts.app.is_shutting_down() || session.task_id.is_empty() {
            return Ok(None);
        }
        let Some(project_id) = self.project_of(session_id) else {
            return Ok(None);
        };
        let repos = parts.repos.of(Some(&project_id))?;
        let Some(task) = repos.tasks().get_by_id(&session.task_id)? else {
            return Ok(None);
        };
        let has = |text: Option<&str>| text.is_some_and(|text| !text.is_empty());
        let has_worktree = has(task.worktree_path.as_deref());
        if has_worktree {
            parts.counts.feature(AnalyticsFeature::WorktreeSession);
        }
        if has(task.profile_id.as_deref()) {
            parts.counts.feature(AnalyticsFeature::BoardProfile);
        }
        Ok(Some(has_worktree))
    }

    /// A session that waited for its turn runs.
    fn promote(&self, session_id: &str, project_id: &str) -> Result<(), Failure> {
        let repos = self.parts.repos.of(Some(project_id))?;
        let records = repos.sessions();
        let Some(session) = self.parts.sessions.get(session_id) else {
            return Ok(());
        };
        if let Some(record) =
            resolve_own_session_record(&records, Some(session_id), &session.task_id)?
        {
            let rows = SessionRows {
                sessions: &records,
                stamps: &*self.parts.repos.stamps,
            };
            rows.promote(&record.id)?;
        }
        Ok(())
    }

    /// `session-removed`
    pub(super) fn session_removed(&self, session_id: &str, session: &Session) {
        self.held_back.forget(session_id);
        self.parts.kept.forget_path(session_id);
        let windows = &self.parts.windows;
        if !windows.is_closed() {
            let values = [json!(session_id), json!(session), json!(session.project_id)];
            windows.broadcast(ipc::SESSION_REMOVED, &values);
        }
    }

    /// `agent-session-id`: the agent says which conversation it has.
    pub(super) fn agent_named_itself(
        &self,
        session_id: &str,
        task_id: &str,
        project_id: &str,
        agent_session_id: &str,
    ) {
        let recovered = self.parts.repos.of(Some(project_id)).and_then(|repos| {
            let records = repos.sessions();
            let rows = SessionRows {
                sessions: &records,
                stamps: &*self.parts.repos.stamps,
            };
            rows.recover_stale_session_id(session_id, task_id, agent_session_id)?;
            Ok(())
        });
        if let Err(error) = recovered {
            self.report("stale_session_id", &*error);
        }
    }
}
