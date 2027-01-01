//! A workflow's own agent, which plans it and answers for it: `workflow-agent.ts`.

mod access;
pub mod agent_app;
pub(super) mod agent_effort;
pub(super) mod agent_prompt;
pub(super) mod agent_record;
mod events;
mod start;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::workflows::{awaits_first_agent, refusals};
use kangentic_shared_types::{
    ActivityState, Number, Session, SessionStatus, WorkflowAgentStatus, WorkflowAgentSummary,
    WorkflowAgentSummaryState, WorkflowState,
};

use crate::error::{Result, WorkflowError};
use crate::service::home::given;
use crate::workflows::Workflows;

pub use access::{ProjectAccess, ProjectAccessWhen, ReadableProject};
use start::{Opening, StartRequest};

/// The size of the terminal an agent starts in.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AgentGrid {
    pub cols: Option<Number>,
    pub rows: Option<Number>,
}

/// What came of moving a running agent to another account: `RestartOutcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RestartOutcome {
    Moved,
    /// Not now. The caller asks again.
    Deferred,
    Failed,
}

/// Another project that the agent should be able to read.
#[derive(Debug, Clone)]
struct PendingAccess {
    home_project_id: String,
    /// What the agent is told when it starts again.
    message: String,
}

/// A session that went on with a conversation, which may turn out to be gone.
#[derive(Debug, Clone)]
struct ResumedConversation {
    home_project_id: String,
    workflow_id: String,
    grid: AgentGrid,
}

/// What is kept of one workflow's agent until the workflow's agent ends.
#[derive(Debug, Default)]
struct Remembered {
    is_paused_by_user: bool,
    /// The folders it could read when it started.
    granted: HashSet<String>,
    pending_access: Option<PendingAccess>,
    grid: Option<AgentGrid>,
    last_reply_at: Option<String>,
    /// The session that started over, because the conversation before it could not be resumed.
    started_over_session_id: Option<String>,
}

/// What the original keeps in the maps of its module.
#[derive(Default)]
pub(crate) struct AgentState {
    /// The starts that are under way, by workflow.
    openings: RefCell<IndexMap<String, Opening>>,
    remembered: RefCell<HashMap<String, Remembered>>,
    resumed: RefCell<HashMap<String, ResumedConversation>>,
    /// What each session did last.
    activity: RefCell<HashMap<String, ActivityState>>,
}

impl AgentState {
    fn with<T>(&self, workflow_id: &str, change: impl FnOnce(&mut Remembered) -> T) -> T {
        change(
            self.remembered
                .borrow_mut()
                .entry(workflow_id.to_owned())
                .or_default(),
        )
    }

    fn is_paused_by_user(&self, workflow_id: &str) -> bool {
        self.with(workflow_id, |remembered| remembered.is_paused_by_user)
    }

    fn take_pending_access(&self, workflow_id: &str) -> Option<PendingAccess> {
        self.with(workflow_id, |remembered| remembered.pending_access.take())
    }

    fn grid(&self, workflow_id: &str) -> Option<AgentGrid> {
        self.with(workflow_id, |remembered| remembered.grid)
    }
}

/// The workflow whose agent runs in the session.
fn workflow_of(session: &Session) -> Option<&str> {
    given(session.workflow_id.as_ref()?.as_ref())
}

const fn status(session: Option<Session>) -> WorkflowAgentStatus {
    WorkflowAgentStatus {
        session,
        unavailable: None,
        setup_needed: false,
        starts_on_request: false,
    }
}

fn answer(
    status: Result<WorkflowAgentStatus>,
) -> LocalBoxFuture<'static, Result<WorkflowAgentStatus>> {
    std::future::ready(status).boxed_local()
}

impl Workflows {
    /// `workflowAgentSummary`: `None` while no agent runs or is paused.
    #[must_use]
    pub fn agent_summary(&self, workflow_id: &str) -> Option<WorkflowAgentSummary> {
        let session = self.agent_session(workflow_id)?;
        let state = match session.status {
            SessionStatus::Suspended => WorkflowAgentSummaryState::Paused,
            SessionStatus::Running if self.is_agent_active(&session.id) => {
                WorkflowAgentSummaryState::Active
            }
            SessionStatus::Running => WorkflowAgentSummaryState::Idle,
            _ => return None,
        };
        let (last_reply_at, started_over) = self.agent.with(workflow_id, |remembered| {
            let started_over = remembered.started_over_session_id.clone();
            (remembered.last_reply_at.clone(), started_over)
        });
        Some(WorkflowAgentSummary {
            state,
            last_reply_at,
            started_over_session_id: started_over.filter(|id| *id == session.id),
        })
    }

    /// `requireWorkflowAgentIdle`
    ///
    /// # Errors
    /// While the agent works.
    pub fn require_agent_idle(&self, workflow_id: &str) -> Result<()> {
        let running = self.running_agent_session(workflow_id);
        if running.is_some_and(|session| self.is_agent_active(&session.id)) {
            let refusal = refusals::agent_working().english();
            return Err(WorkflowError::Refused(format!("{refusal}.")));
        }
        Ok(())
    }

    /// `findWorkflowAgentSession`
    #[must_use]
    pub fn agent_session(&self, workflow_id: &str) -> Option<Session> {
        let sessions = self.app.sessions.list();
        sessions.into_iter().find(|session| {
            session.workflow_id.as_ref().and_then(Option::as_deref) == Some(workflow_id)
                && session.status != SessionStatus::Exited
        })
    }

    fn running_agent_session(&self, workflow_id: &str) -> Option<Session> {
        self.agent_session(workflow_id)
            .filter(|session| session.status == SessionStatus::Running)
    }

    fn is_agent_active(&self, session_id: &str) -> bool {
        is_active(self.app.sessions.activity(session_id))
    }

    /// `openWorkflowAgent`: the agent that is there, or a new start. A plan that no agent has seen waits for
    /// somebody to ask. The start goes on when nobody waits for the answer.
    pub fn open_agent(
        self: &Rc<Self>,
        home_project_id: &str,
        workflow_id: &str,
        grid: AgentGrid,
    ) -> LocalBoxFuture<'static, Result<WorkflowAgentStatus>> {
        if let Some(existing) = self.agent_session(workflow_id) {
            return answer(Ok(status(Some(existing))));
        }
        if let Some(opening) = self.opening(workflow_id) {
            return opening;
        }
        match self.has_plan_no_agent_saw(home_project_id, workflow_id) {
            Err(error) => return answer(Err(error)),
            Ok(true) => {
                return answer(Ok(WorkflowAgentStatus {
                    starts_on_request: true,
                    ..status(None)
                }));
            }
            Ok(false) => {}
        }
        self.agent.with(workflow_id, |remembered| {
            remembered.is_paused_by_user = false
        });
        self.start_agent_once(StartRequest::new(home_project_id, workflow_id, grid))
    }

    /// `planNoAgentHasSeen`
    fn has_plan_no_agent_saw(&self, home_project_id: &str, workflow_id: &str) -> Result<bool> {
        let workflow = match self.existing_database(home_project_id)? {
            Some(database) => self.workflows_in(&database).get_by_id(workflow_id)?,
            None => None,
        };
        let Some(workflow) = workflow.filter(|workflow| workflow.agent_name.is_none()) else {
            return Ok(false);
        };
        let task_count = if workflow.state == WorkflowState::Draft {
            workflow.draft.as_ref().map_or(0, |draft| draft.tasks.len())
        } else {
            self.workflow_tasks(home_project_id, workflow_id)?.len()
        };
        Ok(awaits_first_agent(&workflow, task_count))
    }

    /// `resumeWorkflowAgent`: the person asked for it, so a pause of theirs is over.
    pub fn resume_agent(
        self: &Rc<Self>,
        home_project_id: &str,
        workflow_id: &str,
        grid: AgentGrid,
    ) -> LocalBoxFuture<'static, Result<WorkflowAgentStatus>> {
        self.agent.with(workflow_id, |remembered| {
            remembered.is_paused_by_user = false
        });
        let existing = self.agent_session(workflow_id);
        if let Some(existing) =
            existing.filter(|session| session.status != SessionStatus::Suspended)
        {
            return answer(Ok(status(Some(existing))));
        }
        self.start_agent_once(StartRequest::new(home_project_id, workflow_id, grid))
    }

    /// `pauseWorkflowAgent`. A pause of an agent that still starts takes effect once it runs.
    ///
    /// # Errors
    /// When its session cannot be suspended.
    pub async fn pause_agent(&self, workflow_id: &str) -> Result<()> {
        self.agent.with(workflow_id, |remembered| {
            remembered.is_paused_by_user = true
        });
        let session = self.agent_session(workflow_id);
        let Some(session) = session.filter(|session| session.status != SessionStatus::Suspended)
        else {
            return Ok(());
        };
        self.capture_spend(&session);
        self.app.sessions.suspend(&session.id).await
    }

    /// `endWorkflowAgent`: ends its sessions, waits for their exits and removes their files.
    pub async fn end_agent(&self, workflow_id: &str) {
        if let Some(opening) = self.opening(workflow_id) {
            // Whoever asked for the start hears why it failed.
            let _ = opening.await;
        }
        let mut sessions = self.app.sessions.list();
        sessions.retain(|session| {
            session.workflow_id.as_ref().and_then(Option::as_deref) == Some(workflow_id)
        });
        self.agent.remembered.borrow_mut().remove(workflow_id);
        let mut exits = Vec::new();
        for session in &sessions {
            self.agent.resumed.borrow_mut().remove(&session.id);
            self.capture_spend(session);
            self.app.sessions.kill(&session.id);
            exits.push(self.app.sessions.await_exit(&session.id));
            self.app.sessions.remove(&session.id);
        }
        join_all(exits).await;
        for session in &sessions {
            // Without the project's row nobody knows where its files are.
            let Ok(project) = self.app.projects.get(&session.project_id) else {
                continue;
            };
            let folder = project.map_or_else(
                || session.cwd.clone(),
                |project| self.app.hosts.local_folder(&project, &session.cwd),
            );
            // Files that stay cost only their space.
            let _ = self
                .app
                .folders
                .remove(&self.agent_files_folder(&folder, workflow_id));
        }
    }

    /// `endWorkflowAgentsOfProject`: those that start too.
    pub async fn end_agents_of_project(&self, project_id: &str) {
        let sessions = self.app.sessions.list();
        let in_project = sessions
            .iter()
            .filter(|session| session.project_id == project_id);
        let mut workflow_ids: IndexSet<String> = in_project
            .filter_map(workflow_of)
            .map(str::to_owned)
            .collect();
        for (workflow_id, opening) in self.agent.openings.borrow().iter() {
            if opening.home_project_id == project_id {
                workflow_ids.insert(workflow_id.clone());
            }
        }
        let ends = workflow_ids
            .iter()
            .map(|workflow_id| self.end_agent(workflow_id));
        join_all(ends).await;
    }

    /// Where the agent's status and events are, below the folder it runs in.
    fn agent_files_folder(&self, folder: &str, workflow_id: &str) -> String {
        let platform = self.app.platform;
        platform.join(&[folder, ".kangentic", "sessions", workflow_id])
    }

    /// The id of the conversation the workflow's row has.
    fn recorded_conversation_id(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<String>> {
        let Some(database) = self.existing_database(home_project_id)? else {
            return Ok(None);
        };
        let workflow = self.workflows_in(&database).get_by_id(workflow_id)?;
        let recorded = workflow.and_then(|workflow| workflow.agent_session_id);
        Ok(recorded.filter(|id| !id.is_empty()))
    }

    /// Reports a failure, unless it is only that the app closes.
    fn report_unless_closed(&self, error: &WorkflowError, stage: &'static str) {
        if !error.is_closed_connection() {
            self.report(error, stage);
        }
    }
}
