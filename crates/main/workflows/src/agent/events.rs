//! What the sessions of the workflows' agents do, and what they spend. The original's
//! `registerWorkflowAgentLifecycle` listens to the session manager. Here its owner calls these methods.

use std::rc::Rc;

use kangentic_db_repositories::WorkflowAgentConversation;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ActivityState, Session, WorkflowState};

use super::start::StartRequest;
use super::{ResumedConversation, workflow_of};
use crate::agent::agent_app::OffTaskAgentTurns;
use crate::error::Result;
use crate::service::home::given;
use crate::workflows::Workflows;

impl Workflows {
    /// `agent-absent`: the shell of the session is there, and no agent runs in it.
    pub fn agent_absent(self: &Rc<Self>, session_id: &str) {
        let absent = self.app.sessions.get(session_id);
        if let Some(absent) = absent.filter(|session| workflow_of(session).is_some()) {
            self.capture_spend(&absent);
        }
        self.start_over_if_resume_failed(session_id, 0);
    }

    /// `activity`
    pub fn agent_activity(self: &Rc<Self>, session_id: &str, activity: ActivityState) {
        let Some(session) = self.app.sessions.get(session_id) else {
            return;
        };
        let Some(workflow_id) = workflow_of(&session) else {
            return;
        };
        let is_idle = activity == ActivityState::Idle;
        let before = self
            .agent
            .activity
            .borrow_mut()
            .insert(session_id.to_owned(), activity);
        if is_idle && is_active(before) {
            let now = self.app.stamps.now();
            self.agent.with(workflow_id, |remembered| {
                remembered.last_reply_at = Some(now)
            });
        }
        self.notify_changed(&session.project_id, workflow_id);
        let owes_access = |remembered: &mut super::Remembered| remembered.pending_access.is_some();
        if is_idle && self.agent.with(workflow_id, owes_access) {
            self.restart_with_access_soon(workflow_id);
        }
    }

    /// `exit`. `is_intentional` when the app ended it.
    pub fn agent_exited(self: &Rc<Self>, session_id: &str, exit_code: i64, is_intentional: bool) {
        self.agent.activity.borrow_mut().remove(session_id);
        if is_intentional {
            self.agent.resumed.borrow_mut().remove(session_id);
            return;
        }
        let ended = self.app.sessions.get(session_id);
        if let Some(ended) = ended.filter(|session| workflow_of(session).is_some()) {
            self.capture_spend(&ended);
        }
        self.start_over_if_resume_failed(session_id, exit_code);
    }

    /// `idle-timeout`
    pub fn agent_idle_timeout(&self, session_id: &str) {
        let Some(session) = self.app.sessions.get(session_id) else {
            return;
        };
        let Some(workflow_id) = workflow_of(&session) else {
            return;
        };
        self.record_turn_tokens(&self.with_conversation_id(&session));
        self.notify_changed(&session.project_id, workflow_id);
    }

    /// `session-removed`
    pub fn agent_session_removed(&self, session_id: &str) {
        self.efforts().forget(session_id);
    }

    /// `agent-session-id`: the agent said which conversation it is in.
    pub fn agent_reported_conversation(
        &self,
        session_id: &str,
        project_id: &str,
        agent_session_id: &str,
    ) {
        let Some(session) = self.app.sessions.get(session_id) else {
            return;
        };
        let Some(workflow_id) = workflow_of(&session) else {
            return;
        };
        let current = self.agent_session(workflow_id);
        if current.is_none_or(|current| current.id != session_id) {
            return;
        }
        match self.record_conversation(&session, workflow_id, project_id, agent_session_id) {
            Ok(true) => self.notify_changed(project_id, workflow_id),
            Ok(false) => {}
            Err(error) => {
                self.report(&error, "agent_conversation_record");
                tracing::warn!(
                    "[WORKFLOW-AGENT] Could not record the conversation the agent reported: {error}"
                );
            }
        }
    }

    /// Whether there was something to record.
    fn record_conversation(
        &self,
        session: &Session,
        workflow_id: &str,
        project_id: &str,
        agent_session_id: &str,
    ) -> Result<bool> {
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(false);
        };
        let repository = self.workflows_in(&database);
        let Some(workflow) = repository.get_by_id(workflow_id)? else {
            return Ok(false);
        };
        if workflow.state == WorkflowState::Done
            || workflow.agent_session_id.as_deref() == Some(agent_session_id)
        {
            return Ok(false);
        }
        let sessions = &self.app.sessions;
        let agent_name = sessions.agent_name(&session.id).or(workflow.agent_name);
        let Some(agent_name) = agent_name.filter(|name| !name.is_empty()) else {
            return Ok(false);
        };
        let cli_target = sessions.cli_target(&session.id);
        repository.set_agent_conversation(
            workflow_id,
            Some(&WorkflowAgentConversation {
                agent_name,
                agent_session_id: Some(agent_session_id.to_owned()),
                cwd: session.cwd.clone(),
                // It is in the form that a row keeps, so there is nothing left to take out of it.
                cli_target: cli_target.and_then(|target| serde_json::to_string(&target).ok()),
            }),
        )?;
        Ok(true)
    }

    /// `startOverIfResumeFailed`: a conversation that the agent's CLI no longer has is not asked for again.
    fn start_over_if_resume_failed(self: &Rc<Self>, session_id: &str, exit_code: i64) {
        let Some(resumed) = self.agent.resumed.borrow_mut().remove(session_id) else {
            return;
        };
        let Some(agent) = self.app.sessions.agent_name(session_id) else {
            return;
        };
        let facts = self.app.adapters.facts(&agent);
        if !facts.is_some_and(|facts| facts.describes_startup_failure) {
            return;
        }
        let workflows = self.clone();
        let session_id = session_id.to_owned();
        self.detach(async move {
            // With no output to read there is no telling what went wrong, and the original leaves it there.
            let Ok(output) = workflows.app.sessions.raw_scrollback(&session_id).await else {
                return;
            };
            let adapters = &workflows.app.adapters;
            let failure = adapters.describe_startup_failure(&agent, &output, exit_code);
            if failure.is_some_and(|failure| !failure.is_empty()) {
                workflows.start_over(&session_id, &resumed).await;
            }
        });
    }

    async fn start_over(self: &Rc<Self>, session_id: &str, resumed: &ResumedConversation) {
        let ResumedConversation {
            home_project_id,
            workflow_id,
            grid,
        } = resumed;
        let live = self.agent_session(workflow_id);
        if live.is_some_and(|live| live.id != session_id) {
            return;
        }
        let forget = || -> Result<bool> {
            let Some(database) = self.existing_database(home_project_id)? else {
                return Ok(false);
            };
            self.workflows_in(&database)
                .forget_agent_session_id(workflow_id)?;
            Ok(true)
        };
        match forget() {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                self.report(&error, "agent_forget_session");
                return;
            }
        }
        tracing::warn!(
            "[WORKFLOW-AGENT] Resume of {} found no conversation; starting a new one.",
            js::first_units(workflow_id, 8)
        );
        let request = StartRequest::new(home_project_id, workflow_id, *grid);
        if let Err(error) = self.start_agent_once(request).await {
            tracing::error!("[WORKFLOW-AGENT] Could not start over: {error}");
        }
    }

    /// `captureSpend`: what the session cost, before it stops.
    pub(super) fn capture_spend(&self, session: &Session) {
        let tracked = self.with_conversation_id(session);
        if let Err(error) = self.app.spending.capture(&tracked) {
            self.report_unless_closed(&error, "agent_db_write");
        }
        self.record_turn_tokens(&tracked);
    }

    /// `withConversationId`: an agent may say its conversation only to the workflow's row.
    fn with_conversation_id(&self, session: &Session) -> Session {
        let mut session = session.clone();
        if given(session.agent_session_id.as_ref()).is_some() {
            return session;
        }
        if let Some(workflow_id) = workflow_of(&session) {
            match self.recorded_conversation_id(&session.project_id, workflow_id) {
                Ok(Some(recorded)) => session.agent_session_id = Some(recorded),
                Ok(None) => {}
                Err(error) => self.report_unless_closed(&error, "agent_db_read"),
            }
        }
        session
    }

    /// `recordTurnTokens`
    fn record_turn_tokens(&self, session: &Session) {
        let sessions = &self.app.sessions;
        let agent = sessions.agent_name(&session.id);
        let facts = agent.and_then(|agent| self.app.adapters.facts(&agent));
        let Some(facts) = facts.filter(|facts| !facts.session_type.is_empty()) else {
            return;
        };
        let Some(agent_session_id) = given(session.agent_session_id.as_ref()) else {
            return;
        };
        if session.cwd.is_empty() {
            return;
        }
        let indexed = self.app.spending.index_turns(OffTaskAgentTurns {
            project_id: session.project_id.clone(),
            session_id: session.id.clone(),
            agent_session_id: agent_session_id.to_owned(),
            session_type: facts.session_type,
            cwd: session.cwd.clone(),
            cli_target: sessions.cli_target(&session.id),
            transcript_path: sessions.reported_transcript_path(&session.id),
        });
        let this = self.this.clone();
        let session_id = session.id.clone();
        self.detach(async move {
            let Err(error) = indexed.await else { return };
            if let Some(workflows) = this.upgrade() {
                workflows.report(&error, "agent_turn_index");
            }
            tracing::warn!(
                "[WORKFLOW-AGENT] Could not record the agent's turn tokens for {}: {error}",
                js::first_units(&session_id, 8)
            );
        });
    }
}
