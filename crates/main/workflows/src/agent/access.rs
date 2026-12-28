//! The other projects a workflow's agent may read, and the restarts that give it more: a folder is granted only
//! when an agent starts.

use std::rc::Rc;

use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_types::{Project, ProjectRemote, Workflow, WorkflowAgentStatus};
use serde::{Deserialize, Serialize};

use super::start::StartRequest;
use super::{PendingAccess, RestartOutcome};
use crate::error::{Result, WorkflowError};
use crate::workflows::Workflows;

/// A project the workflow's agent may read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadableProject {
    pub project_id: String,
    pub name: String,
    pub path: String,
}

/// When the agent can read a project it asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectAccessWhen {
    /// It is the workflow's own project.
    Home,
    Already,
    Now,
    NextTurn,
    NextStart,
    Unsupported,
    /// It is on another computer.
    Elsewhere,
}

/// `ProjectAccessResult`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAccess {
    pub name: String,
    pub path: String,
    pub when: ProjectAccessWhen,
}

fn remote_of(project: &Project) -> Option<&ProjectRemote> {
    project.remote.as_ref()?.as_ref()
}

/// `readableCheckout`: the project's folder as the agent has it. `None` when it is on another computer.
fn readable_checkout(home: Option<&Project>, project: &Project) -> Option<String> {
    match (home.and_then(remote_of), remote_of(project)) {
        (None, None) => Some(resolve_project_root(&project.path).to_owned()),
        (Some(home), Some(remote)) if remote.host_id == home.host_id => Some(remote.path.clone()),
        _ => None,
    }
    .filter(|checkout| !checkout.is_empty())
}

/// `agentFolderOf`
fn agent_folder_of(project: &Project) -> String {
    remote_of(project).map_or_else(
        || resolve_project_root(&project.path).to_owned(),
        |remote| remote.path.clone(),
    )
}

/// `notStartedForLog`
fn not_started_for_log(status: &WorkflowAgentStatus) -> &'static str {
    if status.setup_needed {
        "the Workflow agent setting is not complete"
    } else {
        "the agent is unavailable, and its pane says why"
    }
}

fn did_not_start(status: &WorkflowAgentStatus) -> bool {
    status.setup_needed
        || status
            .unavailable
            .as_ref()
            .is_some_and(|reason| !reason.is_empty())
}

impl Workflows {
    /// `readableProjectsOf`
    ///
    /// # Errors
    /// When the projects of the app cannot be read, or a board's database fails otherwise than `SQLite` does.
    pub fn readable_projects(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
    ) -> Result<Vec<ReadableProject>> {
        let home = self.app.projects.get(home_project_id)?;
        let mut readable = Vec::new();
        for project_id in self.board_project_ids(home_project_id, workflow)? {
            let Some(project) = self.app.projects.get(&project_id)? else {
                continue;
            };
            let Some(path) = readable_checkout(home.as_ref(), &project) else {
                continue;
            };
            if remote_of(&project).is_some() || self.app.folders.exists(&path) {
                readable.push(ReadableProject {
                    project_id,
                    name: project.name,
                    path,
                });
            }
        }
        Ok(readable)
    }

    /// `requestWorkflowAgentProjectAccess`: lets the agent read a project, and starts it again if it has to.
    ///
    /// # Errors
    /// When the project or the workflow is gone, or a database fails.
    pub fn request_agent_project_access(
        self: &Rc<Self>,
        home_project_id: &str,
        workflow_id: &str,
        project_id: &str,
    ) -> Result<ProjectAccess> {
        let refused = |reason: &str| WorkflowError::Refused(reason.to_owned());
        let project = self.app.projects.get(project_id)?;
        let project = project.ok_or_else(|| refused("That project is no longer in Kangentic."))?;
        if project_id == home_project_id {
            return Ok(ProjectAccess {
                path: agent_folder_of(&project),
                name: project.name,
                when: ProjectAccessWhen::Home,
            });
        }
        let database = self
            .existing_database(home_project_id)?
            .ok_or_else(|| refused("This workflow no longer exists."))?;
        let home = self.app.projects.get(home_project_id)?;
        let Some(path) = readable_checkout(home.as_ref(), &project) else {
            return Ok(ProjectAccess {
                path: agent_folder_of(&project),
                name: project.name,
                when: ProjectAccessWhen::Elsewhere,
            });
        };
        self.workflows_in(&database)
            .add_agent_read_project(workflow_id, project_id)?;
        Ok(ProjectAccess {
            name: project.name,
            path,
            when: self.sync_agent_access(home_project_id, workflow_id)?,
        })
    }

    /// `syncWorkflowAgentAccess`
    fn sync_agent_access(
        self: &Rc<Self>,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<ProjectAccessWhen> {
        let Some(session) = self.running_agent_session(workflow_id) else {
            return Ok(ProjectAccessWhen::NextStart);
        };
        let agent = self.app.sessions.agent_name(&session.id);
        let facts = agent.and_then(|agent| self.app.adapters.facts(&agent));
        if !facts.is_some_and(|facts| facts.supports_readable_directories) {
            return Ok(ProjectAccessWhen::Unsupported);
        }
        if self
            .recorded_conversation_id(home_project_id, workflow_id)?
            .is_none()
        {
            return Ok(ProjectAccessWhen::NextStart);
        }
        let Some(missing) = self.missing_checkouts(home_project_id, workflow_id)? else {
            return Ok(ProjectAccessWhen::NextStart);
        };
        if missing.is_empty() {
            return Ok(ProjectAccessWhen::Already);
        }
        let list = missing
            .iter()
            .map(|readable| format!("{} at {}", readable.name, readable.path));
        let list = list.collect::<Vec<_>>().join(", ");
        let pending = PendingAccess {
            home_project_id: home_project_id.to_owned(),
            message: format!(
                "Kangentic restarted you on this conversation so you can read {list}. Carry on where you left off."
            ),
        };
        self.agent.with(workflow_id, |remembered| {
            remembered.pending_access = Some(pending)
        });
        if self.is_agent_active(&session.id) {
            return Ok(ProjectAccessWhen::NextTurn);
        }
        self.restart_with_access_soon(workflow_id);
        Ok(ProjectAccessWhen::Now)
    }

    /// `missingCheckouts`: what it may read and could not when it started. `None` without a workflow.
    fn missing_checkouts(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<Vec<ReadableProject>>> {
        let workflow = match self.existing_database(home_project_id)? {
            Some(database) => self.workflows_in(&database).get_by_id(workflow_id)?,
            None => None,
        };
        let Some(workflow) = workflow else {
            return Ok(None);
        };
        let mut missing = self.readable_projects(home_project_id, &workflow)?;
        self.agent.with(workflow_id, |remembered| {
            missing.retain(|readable| !remembered.granted.contains(&readable.path));
        });
        Ok(Some(missing))
    }

    /// After the caller has answered, because the caller may be the agent that is about to stop.
    pub(super) fn restart_with_access_soon(self: &Rc<Self>, workflow_id: &str) {
        let workflows = self.clone();
        let workflow_id = workflow_id.to_owned();
        let restart = async move { workflows.restart_with_access(&workflow_id).await };
        self.app.background.spawn(Box::pin(restart));
    }

    /// `restartWithAccess`
    async fn restart_with_access(self: &Rc<Self>, workflow_id: &str) {
        let Some(pending) = self.agent.take_pending_access(workflow_id) else {
            return;
        };
        let session = self.running_agent_session(workflow_id);
        let Some(session) = session.filter(|_| !self.agent.is_paused_by_user(workflow_id)) else {
            return;
        };
        if self.is_agent_active(&session.id) {
            self.agent.with(workflow_id, |remembered| {
                remembered.pending_access = Some(pending)
            });
            return;
        }
        match self.missing_checkouts(&pending.home_project_id, workflow_id) {
            Ok(missing) if missing.as_ref().is_none_or(Vec::is_empty) => return,
            Ok(_) => {}
            Err(error) => {
                self.report_unless_closed(&error, "agent_db_read");
                return;
            }
        }
        self.capture_spend(&session);
        let suspended = self.app.sessions.suspend(&session.id).await;
        let is_suspended = suspended.is_ok();
        let restarted = match suspended {
            Ok(()) if self.agent.is_paused_by_user(workflow_id) => return,
            Ok(()) => {
                let grid = self.agent.grid(workflow_id).unwrap_or_default();
                let mut request = StartRequest::new(&pending.home_project_id, workflow_id, grid);
                request.continuation = Some(pending.message.clone());
                self.start_agent_once(request).await
            }
            Err(error) => Err(error),
        };
        match restarted {
            Ok(restarted) if did_not_start(&restarted) => tracing::warn!(
                "[WORKFLOW-AGENT] Stopped to read new project access, but could not start again: {}",
                not_started_for_log(&restarted)
            ),
            Ok(_) => {}
            Err(error) => {
                self.report(&error, "agent_access_restart");
                tracing::error!(
                    "[WORKFLOW-AGENT] Could not restart with the new project access: {error}"
                );
                if !is_suspended && self.running_agent_session(workflow_id).is_some() {
                    self.agent.with(workflow_id, |remembered| {
                        remembered.pending_access.get_or_insert(pending);
                    });
                }
            }
        }
    }

    /// `restartWorkflowAgentOn`: moves a running agent to another account. `is_still_safe` is asked right
    /// before it stops.
    ///
    /// # Errors
    /// When its conversation cannot be read, its session does not stop, or the start fails.
    pub async fn restart_agent_on(
        self: &Rc<Self>,
        workflow_id: &str,
        account_id: &str,
        message: Option<&str>,
        is_still_safe: impl Fn() -> bool,
        session_start_context: Option<&str>,
    ) -> Result<RestartOutcome> {
        let session = self.running_agent_session(workflow_id);
        let Some(session) = session.filter(|_| !self.agent.is_paused_by_user(workflow_id)) else {
            return Ok(RestartOutcome::Failed);
        };
        let conversation = self.recorded_conversation_id(&session.project_id, workflow_id)?;
        if conversation.is_none() || !is_still_safe() {
            return Ok(RestartOutcome::Deferred);
        }
        let owed_access = self.agent.take_pending_access(workflow_id);
        self.capture_spend(&session);
        self.app.sessions.suspend(&session.id).await?;
        if self.agent.is_paused_by_user(workflow_id) {
            return Ok(RestartOutcome::Failed);
        }
        let grid = self.agent.grid(workflow_id).unwrap_or_default();
        let mut request = StartRequest::new(&session.project_id, workflow_id, grid);
        request.continuation = message
            .map(str::to_owned)
            .or(owed_access.map(|owed| owed.message));
        request.account_id = Some(account_id.to_owned());
        request.session_start_context = session_start_context.map(str::to_owned);
        let restarted = self.start_agent_once(request).await?;
        if did_not_start(&restarted) {
            tracing::warn!(
                "[WORKFLOW-AGENT] Stopped to move to another account, but could not start again: {}",
                not_started_for_log(&restarted)
            );
            return Ok(RestartOutcome::Failed);
        }
        let runs_on = restarted.session.and_then(|session| session.account_id);
        Ok(if runs_on.as_deref() == Some(account_id) {
            RestartOutcome::Moved
        } else {
            RestartOutcome::Failed
        })
    }
}
