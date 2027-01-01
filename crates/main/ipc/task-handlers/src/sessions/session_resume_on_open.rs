//! `session-resume-on-open.ts`: opening a task that the idle timeout paused brings its agent back.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::{
    WorkflowHolds, is_liftable_idle_pause,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{LaunchStartPath, Task};

use crate::app::{Failure, HANDLER_STEP, Reports};
use crate::sessions::session_resume::{
    PlainResume, ResumeAcceptance, ResumeOptions, Resuming, SessionResumes, refusal_of,
};

/// `OpenResumeOutcome`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenResumeOutcome {
    NotEligible,
    Live,
    Starting,
}

/// Told the outcome as soon as it is certain.
pub type OnDecided = Box<dyn Fn(OpenResumeOutcome) -> Result<(), Failure>>;

/// `ResumeOnOpenOptions`
#[derive(Default)]
pub struct ResumeOnOpenOptions {
    /// `open` without it.
    pub start_path: Option<LaunchStartPath>,
    pub on_decided: Option<OnDecided>,
}

/// A clone is the same one.
#[derive(Clone)]
pub struct ResumesOnOpen {
    resumes: SessionResumes,
    workflows: Rc<dyn WorkflowHolds>,
    /// `declinedRecordIds`: the paused sessions that cannot go on by themselves. A later open leaves them alone.
    declined: Rc<RefCell<HashSet<String>>>,
}

/// Says what was decided, once.
struct Decision {
    decided: Cell<Option<OpenResumeOutcome>>,
    on_decided: Option<OnDecided>,
    reports: Rc<dyn Reports>,
}

impl Decision {
    fn decide(&self, outcome: OpenResumeOutcome) -> OpenResumeOutcome {
        if let Some(decided) = self.decided.get() {
            return decided;
        }
        self.decided.set(Some(outcome));
        if let Some(Err(error)) = self.on_decided.as_ref().map(|tell| tell(outcome)) {
            let tags = [("area", "session_resume"), ("step", "on_decided_hook")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!("[SESSION_RESUME] onDecided hook threw: {error}");
        }
        outcome
    }
}

impl ResumesOnOpen {
    #[must_use]
    pub fn new(resumes: SessionResumes, workflows: Rc<dyn WorkflowHolds>) -> Self {
        Self {
            resumes,
            workflows,
            declined: Rc::default(),
        }
    }

    /// `isPlainIdleResume`: its agent can go on without a word from anybody.
    fn is_plain_idle_resume(&self, project_id: &str, task: &Task) -> Result<bool, Failure> {
        let lane = {
            let repos = self.resumes.repos.of(Some(project_id))?;
            repos.swimlanes().get_by_id(&task.swimlane_id)?
        };
        if refusal_of(task, lane.as_ref()).is_some() {
            return Ok(false);
        }
        let latest = self.resumes.with_sessions(project_id, |sessions| {
            sessions.get_latest_for_task(&task.id)
        })?;
        let Some(latest) = latest.filter(|latest| !self.declined.borrow().contains(&latest.id))
        else {
            return Ok(false);
        };
        let (workflows, reports) = (&*self.workflows, &*self.resumes.reports);
        if !is_liftable_idle_pause(workflows, reports, task, project_id, Some(&latest)) {
            return Ok(false);
        }
        Ok(self
            .resumes
            .entered_while_paused(project_id, task)?
            .is_none())
    }

    fn decline(&self, project_id: &str, task_id: &str) -> Result<(), Failure> {
        let latest = self
            .resumes
            .with_sessions(project_id, |sessions| sessions.get_latest_for_task(task_id))?;
        self.declined
            .borrow_mut()
            .extend(latest.map(|latest| latest.id));
        Ok(())
    }

    /// The resume that opening the task starts. `None` when there is nothing to start, which is decided then.
    fn begin(
        &self,
        task_id: &str,
        project_id: &str,
        start_path: LaunchStartPath,
        decision: &Rc<Decision>,
    ) -> Result<Option<Resuming>, Failure> {
        let task = self
            .resumes
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        let is_eligible = match &task {
            Some(task) => self.is_plain_idle_resume(project_id, task)?,
            None => false,
        };
        if !is_eligible {
            decision.decide(OpenResumeOutcome::NotEligible);
            return Ok(None);
        }
        if self.resumes.resumes.is_in_flight(task_id) {
            decision.decide(OpenResumeOutcome::Starting);
            return Ok(None);
        }
        let project = project_id.to_owned();
        let accepted = decision.clone();
        let (eligible, eligible_project) = (self.clone(), project.clone());
        let (declines, declined_project, declined_task) =
            (self.clone(), project.clone(), task_id.to_owned());
        let (failures, failed_project) = (self.resumes.failures.clone(), project.clone());
        let options = ResumeOptions {
            project_id: Some(project),
            start_path: Some(start_path),
            on_accepted: Some(Rc::new(move |acceptance| {
                accepted.decide(match acceptance {
                    ResumeAcceptance::Live => OpenResumeOutcome::Live,
                    ResumeAcceptance::Resuming => OpenResumeOutcome::Starting,
                });
                Ok(())
            })),
            plain: Some(PlainResume {
                still_eligible: Rc::new(move |task| {
                    eligible.is_plain_idle_resume(&eligible_project, task)
                }),
                on_declined: Rc::new(move || declines.decline(&declined_project, &declined_task)),
            }),
            on_failed: Some(Rc::new(move |step, error, task| {
                failures.spawn_blocked(task, step, error, &failed_project, start_path)
            })),
            ..ResumeOptions::default()
        };
        Ok(Some(self.resumes.resume(task_id, options)))
    }

    /// `resumeTaskOnOpen`. A failure is reported here, and is no failure of the open. As with
    /// [`SessionResumes::resume`], dropping the answer stops the resume.
    #[must_use]
    pub fn resume(
        &self,
        task_id: &str,
        project_id: Option<&str>,
        options: ResumeOnOpenOptions,
    ) -> LocalBoxFuture<'static, OpenResumeOutcome> {
        let start_path = options.start_path.unwrap_or(LaunchStartPath::Open);
        let decision = Rc::new(Decision {
            decided: Cell::new(None),
            on_decided: options.on_decided,
            reports: self.resumes.reports.clone(),
        });
        let project_id = project_id
            .map(str::to_owned)
            .or_else(|| self.resumes.repos.open.id())
            .filter(|id| !id.is_empty());
        let Some(project_id) = project_id else {
            return Box::pin(ready(decision.decide(OpenResumeOutcome::NotEligible)));
        };
        let begun = self.begin(task_id, &project_id, start_path, &decision);
        let task_id = task_id.to_owned();
        Box::pin(async move {
            let ended = match begun {
                Ok(Some(resume)) => resume.await.map(drop),
                Ok(None) => Ok(()),
                Err(error) => Err(error),
            };
            if let Err(error) = ended {
                let tags = [("area", "session_resume"), ("step", "resume_on_open")];
                decision.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                let task = js::first_units(&task_id, 8);
                tracing::warn!("[SESSION_RESUME] Task {task} did not resume on open: {error}");
            }
            decision.decide(OpenResumeOutcome::NotEligible)
        })
    }
}

impl fmt::Debug for ResumeOnOpenOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumeOnOpenOptions")
            .field("start_path", &self.start_path)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ResumesOnOpen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumesOnOpen")
            .finish_non_exhaustive()
    }
}
