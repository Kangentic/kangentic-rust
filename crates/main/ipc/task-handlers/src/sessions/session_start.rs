//! `session-start.ts`: starts a task's agent, or goes on with it, for a paired phone.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, ready, select};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_shared_domain::sessions::{is_task_paused, task_session_states_of};
use kangentic_shared_types::{LaunchStartPath, Task};
use tokio::sync::oneshot;

use crate::app::{Background, Failure, Sessions};
use crate::sessions::launches::detach;
use crate::sessions::session_resume::SessionResumes;
use crate::sessions::session_resume::{ResumeAcceptance, ResumeOptions, refusal_of};
use crate::sessions::session_resume_on_open::{
    OpenResumeOutcome, ResumeOnOpenOptions, ResumesOnOpen,
};

/// Ready once the start is over. It goes on when nobody waits.
pub type Settled<End> = LocalBoxFuture<'static, End>;

/// `StartTaskSessionResult`
pub enum TaskStart {
    Live,
    Starting {
        settled: Settled<Result<(), Failure>>,
    },
}

/// `OpenTaskSessionResult`
pub enum TaskOpen {
    NotEligible,
    Live,
    Starting { settled: Settled<()> },
}

/// What the start has to do.
enum Decided {
    Live,
    Resume,
    Start { task: Box<Task>, lane_id: String },
}

#[derive(Debug, thiserror::Error)]
#[error("Column {column} not found for task {task}")]
struct ColumnNotFound {
    column: String,
    task: String,
}

#[derive(Clone)]
pub struct SessionStarts {
    pub resumes: SessionResumes,
    pub opens: ResumesOnOpen,
    pub sessions: Rc<dyn Sessions>,
    pub background: Rc<dyn Background>,
}

/// Something to say once, and where it is heard.
fn told_once<Told: 'static>() -> (impl Fn(Told) + 'static, oneshot::Receiver<Told>) {
    let (sender, heard) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    let tell = move |told| {
        if let Some(sender) = sender.take() {
            // Nobody has to listen any more.
            let _ = sender.send(told);
        }
    };
    (tell, heard)
}

impl SessionStarts {
    async fn decide(&self, project_id: &str, task_id: &str) -> Result<Decided, Failure> {
        let _lock = self.resumes.tasks.lock(task_id).await;
        let (task, live_session) = self.resumes.tasks.reconcile(project_id, task_id)?;
        if live_session.is_some() {
            return Ok(Decided::Live);
        }
        let lane = {
            let repos = self.resumes.repos.of(Some(project_id))?;
            repos.swimlanes().get_by_id(&task.swimlane_id)?
        };
        if let Some(refusal) = refusal_of(&task, lane.as_ref()) {
            return Err(RefusalError::new(refusal).into());
        }
        if is_task_paused(&self.sessions.list(), task_id) {
            return Ok(Decided::Resume);
        }
        let Some(lane) = lane else {
            return Err(ColumnNotFound {
                column: task.swimlane_id,
                task: task_id.to_owned(),
            }
            .into());
        };
        Ok(Decided::Start {
            task: Box::new(task),
            lane_id: lane.id,
        })
    }

    /// `startTaskSession`
    ///
    /// # Errors
    /// Why the agent cannot be started, as far as that is known before it starts.
    pub async fn start(&self, project_id: &str, task_id: &str) -> Result<TaskStart, Failure> {
        if let Some(refusal) = self.resumes.refusal_before_lock(project_id, task_id) {
            return Err(RefusalError::new(refusal).into());
        }
        match self.decide(project_id, task_id).await? {
            Decided::Live => Ok(TaskStart::Live),
            Decided::Start { task, lane_id } => {
                let launches = &self.resumes.launches;
                let start =
                    launches.start_explicitly(project_id, &task, &lane_id, LaunchStartPath::Phone);
                Ok(TaskStart::Starting {
                    settled: detach(&*self.background, start),
                })
            }
            Decided::Resume => self.resume(project_id, task_id).await,
        }
    }

    /// Goes on with the agent, and answers as soon as it is certain that it does.
    async fn resume(&self, project_id: &str, task_id: &str) -> Result<TaskStart, Failure> {
        let (accept, accepted) = told_once();
        let (failures, failed_project) = (self.resumes.failures.clone(), project_id.to_owned());
        let options = ResumeOptions {
            project_id: Some(project_id.to_owned()),
            on_accepted: Some(Rc::new(move |acceptance| {
                accept(acceptance);
                Ok(())
            })),
            start_path: Some(LaunchStartPath::Phone),
            on_failed: Some(Rc::new(move |step, error, task| {
                failures.spawn_blocked(task, step, error, &failed_project, LaunchStartPath::Phone)
            })),
            ..ResumeOptions::default()
        };
        let resume = self.resumes.resume(task_id, options);
        let settled = detach(
            &*self.background,
            Box::pin(resume.map(|ended| ended.map(drop))),
        );
        match select(accepted, settled).await {
            Either::Left((Ok(ResumeAcceptance::Live), _)) => Ok(TaskStart::Live),
            Either::Left((Ok(ResumeAcceptance::Resuming), settled)) => {
                Ok(TaskStart::Starting { settled })
            }
            // It ended before it was certain.
            Either::Left((Err(_), settled)) => settled.await.map(|()| already_settled()),
            Either::Right((ended, _)) => ended.map(|()| already_settled()),
        }
    }

    /// `openTaskSession`: a phone shows the task. Only an idle pause ends by that.
    pub async fn open(&self, project_id: &str, task_id: &str) -> TaskOpen {
        let is_live = {
            let sessions = self.sessions.list();
            let states = task_session_states_of(&sessions);
            states.live_task_ids.contains(task_id)
        };
        if is_live {
            return TaskOpen::Live;
        }
        let (decide, decided) = told_once();
        let options = ResumeOnOpenOptions {
            start_path: Some(LaunchStartPath::PhoneOpen),
            on_decided: Some(Box::new(move |outcome| {
                decide(outcome);
                Ok(())
            })),
        };
        let done = self.opens.resume(task_id, Some(project_id), options);
        let done = detach(&*self.background, done);
        // The open always decides before it is over.
        let (outcome, settled): (OpenResumeOutcome, Settled<()>) = match select(decided, done).await
        {
            Either::Left((Ok(outcome), done)) => (outcome, Box::pin(done.map(drop))),
            Either::Left((Err(_), done)) => (done.await, Box::pin(ready(()))),
            Either::Right((outcome, _)) => (outcome, Box::pin(ready(()))),
        };
        match outcome {
            OpenResumeOutcome::NotEligible => TaskOpen::NotEligible,
            OpenResumeOutcome::Live => TaskOpen::Live,
            OpenResumeOutcome::Starting => TaskOpen::Starting { settled },
        }
    }
}

fn already_settled() -> TaskStart {
    TaskStart::Starting {
        settled: Box::pin(ready(Ok(()))),
    }
}

impl fmt::Debug for TaskStart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Live => "Live",
            Self::Starting { .. } => "Starting",
        })
    }
}

impl fmt::Debug for TaskOpen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NotEligible => "NotEligible",
            Self::Live => "Live",
            Self::Starting { .. } => "Starting",
        })
    }
}

impl fmt::Debug for SessionStarts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionStarts")
            .finish_non_exhaustive()
    }
}
