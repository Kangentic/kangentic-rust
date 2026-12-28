//! `session-pause.ts`: pauses a task's agent.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{Session, SuspendedBy};

use crate::app::{
    Failure, HANDLER_STEP, OpenProject, PauseOutcome, Reports, SessionManager, TaskSessions,
};
use crate::session_resume_controllers::ResumesInFlight;

/// Told once a pause or a resume is certain.
pub type OnAccepted<'a> = Box<dyn FnOnce() -> Result<(), Failure> + 'a>;

/// Whether the pause still holds for this session.
pub type StillEligible<'a> = Box<dyn Fn(&Session) -> bool + 'a>;

/// `PauseTaskSessionOptions`
#[derive(Default)]
pub struct PauseOptions<'a> {
    /// The open project without it.
    pub project_id: Option<&'a str>,
    /// Before the agent ends.
    pub on_accepted: Option<OnAccepted<'a>>,
    /// The user without it.
    pub suspended_by: Option<SuspendedBy>,
    /// Asked once the task is locked. With it, a resume that is under way is not called off.
    pub still_eligible: Option<StillEligible<'a>>,
}

#[derive(Clone)]
pub struct SessionPauses {
    pub open: Rc<dyn OpenProject>,
    pub sessions: Rc<dyn SessionManager>,
    pub tasks: Rc<dyn TaskSessions>,
    pub resumes: ResumesInFlight,
    pub reports: Rc<dyn Reports>,
}

impl SessionPauses {
    /// `pauseTaskSession`. It calls off a resume, and has its place in line for the task, when this returns.
    ///
    /// # Errors
    /// A refusal when no project is meant or there is no such task. Otherwise why the pause cannot be written, or
    /// why the agent does not end.
    pub fn pause<'a>(
        &'a self,
        task_id: &'a str,
        options: PauseOptions<'a>,
    ) -> LocalBoxFuture<'a, Result<PauseOutcome, Failure>> {
        if options.still_eligible.is_none() {
            self.resumes.abort(task_id);
        }
        let lock = self.tasks.lock(task_id);
        Box::pin(async move {
            let _lock = lock.await;
            self.pause_locked(task_id, options).await
        })
    }

    async fn pause_locked(
        &self,
        task_id: &str,
        options: PauseOptions<'_>,
    ) -> Result<PauseOutcome, Failure> {
        let project_id = options
            .project_id
            .map(str::to_owned)
            .or_else(|| self.open.id());
        let project_id = project_id
            .filter(|id| !id.is_empty())
            .ok_or_else(|| RefusalError::new("No project is currently open"))?;
        let (_, live_session) = self.tasks.reconcile(&project_id, task_id)?;
        let Some(live_session) = live_session else {
            return Ok(PauseOutcome::NotLive);
        };
        if options
            .still_eligible
            .is_some_and(|holds| !holds(&live_session))
        {
            return Ok(PauseOutcome::Declined);
        }
        let suspended_by = options.suspended_by.unwrap_or(SuspendedBy::User);
        self.tasks
            .write_suspend(&project_id, task_id, suspended_by)?;
        if let Some(Err(error)) = options.on_accepted.map(|tell| tell()) {
            let tags = [("area", "session_resume"), ("step", "caller_hook")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!("[SESSION_SUSPEND] onAccepted hook threw: {error}");
        }
        self.sessions
            .suspend(&live_session.id, Some(suspended_by))
            .await?;
        Ok(PauseOutcome::Paused)
    }
}

impl fmt::Debug for PauseOptions<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PauseOptions")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for SessionPauses {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionPauses")
            .finish_non_exhaustive()
    }
}
