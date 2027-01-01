//! `session-resume-for-agent.ts`: an agent resumes a paused task because the user asked it to.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::held_messages::HoldOutcome;
use kangentic_automations::turn_end::OwnerTurns;
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::{WorkflowHolds, is_held_by_workflow};
use kangentic_shared_domain::sessions::{
    ResumeBlockReason, is_task_paused, resume_block_reason_for_task,
};
use kangentic_shared_types::{LaunchStartPath, Number, Session, SessionStatus, Task};
use serde::Serialize;

use crate::app::{AppState, Background, Failure, KeptRepos, Sessions, Timers};
use crate::sessions::launches::detach;
use crate::sessions::session_resume::{ResumeOptions, SessionResumes};

/// `START_SETTLE_POLL_MS`
const START_SETTLE_POLL: Duration = Duration::from_millis(500);

/// `START_SETTLE_WAIT_MS`
const START_SETTLE_WAIT_MS: f64 = 600_000.0;

/// `isOwnersCall`
pub trait OwnersCalls {
    fn is_owners_call<'a>(&'a self, caller_session_id: Option<&'a str>)
    -> LocalBoxFuture<'a, bool>;
}

impl OwnersCalls for OwnerTurns {
    fn is_owners_call<'a>(
        &'a self,
        caller_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(Self::is_owners_call(self, caller_session_id))
    }
}

/// `ResumeTaskForAgentInput`
#[derive(Default)]
pub struct ResumeForAgent<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
    pub caller_session_id: Option<&'a str>,
    /// Holds a message for the agent, once nothing else speaks against the resume.
    pub hold_message: Option<Box<dyn FnOnce() -> HoldOutcome + 'a>>,
}

/// `ResumeForAgentRefusal`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum ResumeForAgentRefusal {
    NotOwner,
    Column { column: ResumeBlockReason },
    NotPaused,
    WorkflowPaused,
    WorkflowRecovery,
    HoldRefused { error: String },
}

/// `ResumeTaskForAgentOutcome`. `held` says that the message is held for the agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ResumeForAgentOutcome {
    Refused {
        display_id: Number,
        refusal: ResumeForAgentRefusal,
    },
    Live {
        display_id: Number,
        session_id: String,
    },
    Resumed {
        display_id: Number,
        held: bool,
    },
    Queued {
        display_id: Number,
        held: bool,
    },
    /// It is starting already.
    InFlight {
        display_id: Number,
        held: bool,
    },
    /// Something else took the place of the resume.
    Superseded {
        display_id: Number,
        held: bool,
    },
    Failed {
        display_id: Number,
        held: bool,
        error: String,
    },
}

#[derive(Debug, thiserror::Error)]
#[error("No task {task} in project {project}")]
struct NoSuchTask {
    task: String,
    project: String,
}

/// The parts of the app that these resumes go through.
#[derive(Clone)]
pub struct AgentResumeParts {
    pub resumes: SessionResumes,
    pub sessions: Rc<dyn Sessions>,
    pub workflows: Rc<dyn WorkflowHolds>,
    pub owners: Rc<dyn OwnersCalls>,
    pub app: Rc<dyn AppState>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

pub struct ResumesForAgents {
    parts: AgentResumeParts,
    /// `tasksAwaitingStart`
    awaiting_start: RefCell<HashSet<String>>,
}

impl ResumesForAgents {
    #[must_use]
    pub fn new(parts: AgentResumeParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            awaiting_start: RefCell::default(),
        })
    }

    fn task(&self, input: &ResumeForAgent<'_>) -> Result<Task, Failure> {
        let repos = self.parts.resumes.repos.kept(input.project_id)?;
        let task = repos.tasks().get_by_id(input.task_id)?;
        let missing = || NoSuchTask {
            task: input.task_id.to_owned(),
            project: input.project_id.to_owned(),
        };
        Ok(task.ok_or_else(missing)?)
    }

    /// `resumeTaskForAgent`
    ///
    /// # Errors
    /// When there is no such task, or its project cannot be read. A resume that fails is an outcome.
    pub async fn resume(
        self: &Rc<Self>,
        input: ResumeForAgent<'_>,
    ) -> Result<ResumeForAgentOutcome, Failure> {
        let parts = &self.parts;
        drop(parts.resumes.repos.of(Some(input.project_id))?);
        let display_id = self.task(&input)?.display_id;
        let refused = |refusal| {
            Ok(ResumeForAgentOutcome::Refused {
                display_id,
                refusal,
            })
        };
        if !parts.owners.is_owners_call(input.caller_session_id).await {
            return refused(ResumeForAgentRefusal::NotOwner);
        }
        let task = self.task(&input)?;
        let live_session = parts.resumes.sessions.find_live_by_task(&task.id);
        if let Some(session) = &live_session
            && parts.resumes.sessions.is_writable(&session.id)
        {
            return Ok(ResumeForAgentOutcome::Live {
                display_id,
                session_id: session.id.clone(),
            });
        }
        let lane = {
            let repos = parts.resumes.repos.kept(input.project_id)?;
            repos.swimlanes().get_by_id(&task.swimlane_id)?
        };
        let role = lane.as_ref().and_then(|lane| lane.role.as_ref()?.known());
        if let Some(column) = resume_block_reason_for_task(&task, role) {
            return refused(ResumeForAgentRefusal::Column { column });
        }
        if is_held_by_workflow(
            &*parts.workflows,
            &*parts.resumes.reports,
            &task,
            input.project_id,
        ) {
            return refused(ResumeForAgentRefusal::WorkflowPaused);
        }
        if parts.workflows.is_under_recovery(&task.id) {
            return refused(ResumeForAgentRefusal::WorkflowRecovery);
        }
        let is_waiting = live_session
            .as_ref()
            .is_some_and(|session| session.status == SessionStatus::Queued);
        let is_in_flight = self.is_start_coming_up(&task.id, live_session.as_ref(), false);
        if !is_waiting && !is_in_flight && !is_task_paused(&parts.sessions.list(), &task.id) {
            return refused(ResumeForAgentRefusal::NotPaused);
        }
        let mut held = false;
        if let Some(hold) = input.hold_message {
            if let HoldOutcome::Refused { error } = hold() {
                return refused(ResumeForAgentRefusal::HoldRefused { error });
            }
            held = true;
        }
        if is_waiting {
            return Ok(ResumeForAgentOutcome::Queued { display_id, held });
        }
        if is_in_flight {
            if held {
                self.hand_over_when_start_settles(input.project_id, &task.id);
            }
            return Ok(ResumeForAgentOutcome::InFlight { display_id, held });
        }
        let (failures, failed_project) =
            (parts.resumes.failures.clone(), input.project_id.to_owned());
        let options = ResumeOptions {
            project_id: Some(input.project_id.to_owned()),
            start_path: Some(LaunchStartPath::Agent),
            on_failed: Some(Rc::new(move |step, error, task| {
                failures.spawn_blocked(task, step, error, &failed_project, LaunchStartPath::Agent)
            })),
            ..ResumeOptions::default()
        };
        let resuming = detach(&*parts.background, parts.resumes.resume(&task.id, options));
        Ok(match resuming.await {
            Ok(None) => ResumeForAgentOutcome::Superseded { display_id, held },
            Ok(Some(session)) if session.status == SessionStatus::Queued => {
                ResumeForAgentOutcome::Queued { display_id, held }
            }
            Ok(Some(_)) => ResumeForAgentOutcome::Resumed { display_id, held },
            Err(error) => ResumeForAgentOutcome::Failed {
                display_id,
                held,
                error: error.to_string(),
            },
        })
    }

    /// `isStartComingUp`
    fn is_start_coming_up(
        &self,
        task_id: &str,
        live_session: Option<&Session>,
        is_writable: bool,
    ) -> bool {
        let is_silent = live_session.is_some_and(|session| session.status != SessionStatus::Queued);
        self.parts.resumes.resumes.is_in_flight(task_id) || (is_silent && !is_writable)
    }

    /// `handOverWhenStartSettles`: gives the held messages to the agent once the start that is under way is over.
    fn hand_over_when_start_settles(self: &Rc<Self>, project_id: &str, task_id: &str) {
        if !self.awaiting_start.borrow_mut().insert(task_id.to_owned()) {
            return;
        }
        let deadline = self.parts.timers.now_ms() + START_SETTLE_WAIT_MS;
        self.check_start_later(project_id.to_owned(), task_id.to_owned(), deadline);
    }

    fn check_start_later(self: &Rc<Self>, project_id: String, task_id: String, deadline: f64) {
        let this = self.clone();
        self.parts.timers.after(START_SETTLE_POLL, move || {
            this.check_start(project_id, task_id, deadline);
        });
    }

    fn check_start(self: &Rc<Self>, project_id: String, task_id: String, deadline: f64) {
        if !self.parts.app.is_shutting_down() {
            let sessions = &self.parts.resumes.sessions;
            let session = sessions.find_live_by_task(&task_id);
            let is_writable = session
                .as_ref()
                .is_some_and(|session| sessions.is_writable(&session.id));
            let is_coming_up = self.is_start_coming_up(&task_id, session.as_ref(), is_writable);
            if is_coming_up && self.parts.timers.now_ms() < deadline {
                self.check_start_later(project_id, task_id, deadline);
                return;
            }
            if let Some(session) = session.filter(|_| is_writable) {
                let held = &self.parts.resumes.held;
                held.hand_over(&project_id, &task_id, Some(&session.id));
            }
        }
        self.awaiting_start.borrow_mut().remove(&task_id);
    }
}

impl fmt::Debug for ResumeForAgent<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumeForAgent")
            .field("project_id", &self.project_id)
            .field("task_id", &self.task_id)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ResumesForAgents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumesForAgents")
            .finish_non_exhaustive()
    }
}
