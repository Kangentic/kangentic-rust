//! The messages that ask something of one session, or of a task.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_commands::retrieval::SessionSummaries;
use kangentic_agent_common::terminal_links::resolve_link_path::SessionLinkFacts;
use kangentic_agent_launch::launch::resolve_execution_target;
use kangentic_pr::linking::LinkPrOptions;
use kangentic_pr::shared::connector::PrLookupCaller;
use kangentic_protocol::events::event::BoardChange;
use kangentic_retrieval_index::calls::{CallTimeout, call};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::pty::ScrollbackInvokeResult;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AssistantMessageTrailEntry, LaunchStartPath, Number,
    PRLinkStatus, QueueSnapshot, Session, SessionEvent, SessionSummary, SessionUsage,
    SpawnSessionInput, TaskResolvePrResult, TaskUpdateInput,
};
use kangentic_transition_engine::session_lifecycle::{SessionEnd, SessionRows};
use kangentic_usage_stats::merge_tool_breakdowns;

use super::parts::{OwnCalls, PauseRequest, ResumeRequest, SessionPullRequests};
use super::{AppSessions, ProjectRepos, RetrievalCalls};
use crate::app::{Failure, SenderPage, TaskBoardChange, TaskWriteAnnouncer};
use crate::task_update::no_change;

/// `markOwnCallIdle`: an agent that waits for one of the app's own tools is not idle for the user.
#[must_use]
pub fn mark_own_call_idle(
    own_calls: &dyn OwnCalls,
    session_id: &str,
    state: ActivityState,
    mut reason: ActivityReason,
) -> ActivityReason {
    if state == ActivityState::Idle
        && let ActivityReason::Idle { in_own_call, .. } = &mut reason
        && own_calls.is_in_own_call(session_id)
    {
        *in_own_call = Some(true);
    }
    reason
}

impl AppSessions {
    /// `IPC.SESSION_SPAWN`. The page does not say how its prompt goes in or what a resume found.
    ///
    /// # Errors
    /// A refusal when no project is meant. Otherwise why the session did not start.
    pub async fn spawn_session(
        &self,
        input: SpawnSessionInput,
        project_id: Option<&str>,
    ) -> Result<Session, Failure> {
        let project_id = self.project(project_id).ok_or_else(|| {
            RefusalError::new("Cannot spawn session: no project is currently open")
        })?;
        let input = SpawnSessionInput {
            project_id,
            start_path: LaunchStartPath::Board,
            opening_prompt: None,
            session_id_creation: None,
            resume_evidence: Some(None),
            ..input
        };
        self.parts.sessions.spawn(input).await
    }

    /// `IPC.SESSION_KILL`
    ///
    /// # Errors
    /// When the terminal does not end.
    pub async fn kill(&self, session_id: &str) -> Result<(), Failure> {
        let task_id = self.parts.sessions.task_of(session_id);
        let _lock = match task_id.filter(|id| !id.is_empty()) {
            Some(task_id) => Some(self.parts.locks.lock(&task_id).await),
            None => None,
        };
        self.parts.sessions.kill(session_id)
    }

    /// `sessionLinkFacts`: where the paths a session prints are. `None` for a session without a terminal.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn link_facts(&self, session_id: &str) -> Result<Option<SessionLinkFacts>, Failure> {
        let parts = &self.parts;
        let Some(context) = parts.sessions.path_context(session_id) else {
            return Ok(None);
        };
        let project = parts.repos.projects.get(&context.project_id)?;
        let agent_name = parts.sessions.agent_name(session_id);
        let runs_on_remote_server =
            agent_name
                .filter(|name| !name.is_empty())
                .is_some_and(|name| {
                    let config = match &project {
                        Some(project) => parts.settings.effective(&project.path),
                        None => parts.settings.global(),
                    };
                    let agent = &config.agent;
                    // A target that cannot be made out is no reason to look on this computer.
                    !matches!(
                        resolve_execution_target(&name, &agent.execution_servers, &agent.execution),
                        Ok(None)
                    )
                });
        Ok(Some(SessionLinkFacts {
            shell: context.shell,
            command_cwd: context.command_folder,
            cli_target: context.cli_target,
            runs_on_remote_server,
        }))
    }

    /// `IPC.SESSION_RESOLVE_LINK_PATHS`: whether each path is there.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn resolve_link_paths(
        &self,
        session_id: &str,
        printed_paths: Vec<String>,
    ) -> Result<Vec<bool>, Failure> {
        match self.link_facts(session_id)? {
            Some(facts) => self.parts.links.present(printed_paths, facts).await,
            None => Ok(vec![false; printed_paths.len()]),
        }
    }

    /// `IPC.SESSION_REVEAL_LINK_PATH`: whether the path is there and was shown.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn reveal_link_path(
        &self,
        session_id: &str,
        printed_path: String,
    ) -> Result<bool, Failure> {
        match self.link_facts(session_id)? {
            Some(facts) => self.parts.links.reveal(printed_path, facts).await,
            None => Ok(false),
        }
    }

    /// `IPC.SESSION_RECONCILE`: the task's live session.
    ///
    /// # Errors
    /// When the project's rows cannot be read or written.
    pub fn reconcile(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<Option<Session>, Failure> {
        match self.project(project_id) {
            Some(project_id) => self.parts.session_refs.reconcile(&project_id, task_id),
            None => Ok(None),
        }
    }

    /// `IPC.SESSION_GET_SCROLLBACK`, with the number of a request
    ///
    /// # Errors
    /// When the terminals' process does not answer.
    pub async fn scrollback_for_page(
        &self,
        session_id: &str,
        page: u64,
        request: u64,
    ) -> Result<ScrollbackInvokeResult, Failure> {
        self.parts
            .sessions
            .scrollback_for_page(session_id, page, request)
            .await
    }

    /// `IPC.SESSION_GET_SCROLLBACK`, without the number of a request
    ///
    /// # Errors
    /// When the terminals' process does not answer.
    pub async fn scrollback(&self, session_id: &str) -> Result<String, Failure> {
        self.parts.sessions.scrollback(session_id).await
    }

    /// `IPC.SESSION_GET_USAGE`. An empty project is every project, here and in the next three.
    #[must_use]
    pub fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage> {
        self.parts.sessions.usage(given(project_id))
    }

    /// `IPC.SESSION_GET_ACTIVITY`
    #[must_use]
    pub fn activity(&self, project_id: Option<&str>) -> IndexMap<String, ActivityState> {
        self.parts.sessions.activity(given(project_id))
    }

    /// `IPC.SESSION_GET_ACTIVITY_REASONS`
    #[must_use]
    pub fn activity_reasons(&self, project_id: Option<&str>) -> IndexMap<String, ActivityReason> {
        self.parts.sessions.activity_reasons(given(project_id))
    }

    /// `IPC.SESSION_GET_EVENTS_CACHE`
    #[must_use]
    pub fn events(&self, project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>> {
        self.parts.sessions.events(given(project_id))
    }

    /// `IPC.SESSION_SUSPEND`
    ///
    /// # Errors
    /// When the session cannot be paused.
    pub async fn suspend(&self, task_id: &str, project_id: Option<&str>) -> Result<(), Failure> {
        let request = PauseRequest {
            project_id: project_id.map(str::to_owned),
            ..PauseRequest::default()
        };
        self.parts.pauses.pause(task_id, request).await?;
        Ok(())
    }

    /// `IPC.SESSION_RESUME`
    ///
    /// # Errors
    /// Why the task's agent did not start.
    pub async fn resume(
        &self,
        task_id: &str,
        prompt: Option<String>,
        project_id: Option<&str>,
    ) -> Result<Option<Session>, Failure> {
        let request = ResumeRequest {
            project_id: project_id.map(str::to_owned),
            prompt,
            ..ResumeRequest::default()
        };
        self.parts.resumes.resume(task_id, request).await
    }

    /// `IPC.SESSION_RESUME_ON_OPEN`
    ///
    /// # Errors
    /// Why the task's agent did not start.
    pub async fn resume_on_open(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        self.parts.resumes.resume_on_open(task_id, project_id).await
    }

    /// `IPC.SESSION_RESET`: ends the task's session, and forgets it.
    ///
    /// # Errors
    /// A refusal when there is no such task, or no project is meant. Otherwise why its rows were not written.
    pub async fn reset(&self, task_id: &str, project_id: Option<&str>) -> Result<(), Failure> {
        let parts = &self.parts;
        parts.running_resumes.abort(task_id);
        let _lock = parts.locks.lock(task_id).await;
        let project_id = self.project(project_id);
        let repos = parts
            .repos
            .of(Some(project_id.as_deref().unwrap_or_default()))?;
        let tasks = repos.tasks();
        let task = tasks
            .get_by_id(task_id)?
            .ok_or_else(|| RefusalError::new(format!("Task {task_id} not found")))?;
        if let Some(session_id) = task.session_id.filter(|id| !id.is_empty()) {
            parts.sessions.kill(&session_id)?;
        }
        parts.sessions.remove_of_task(task_id);
        let records = repos.sessions();
        if let Some(latest) = records.get_latest_for_task(task_id)? {
            let rows = SessionRows {
                sessions: &records,
                stamps: &*parts.repos.stamps,
            };
            rows.mark_exited(&*parts.browser, &latest.id, SessionEnd::default())?;
        }
        tasks.update(TaskUpdateInput {
            session_id: Some(None),
            ..no_change(task_id)
        })?;
        Ok(())
    }

    /// `IPC.SESSION_GET_SUMMARY`: what a task's sessions used, in the open project.
    ///
    /// # Errors
    /// When its rows cannot be read.
    pub fn summary(&self, task_id: &str) -> Result<Option<SessionSummary>, Failure> {
        summary_of_task(&self.parts.repos, self.project(None), task_id)
    }

    /// `IPC.SESSION_LIST_SUMMARIES`: the same for each task of the open project, by the task's id.
    ///
    /// # Errors
    /// When the search worker is not there, or cannot read them.
    pub async fn summaries(&self) -> Result<IndexMap<String, SessionSummary>, Failure> {
        summaries_of_project(&*self.parts.retrieval, self.project(None)).await
    }

    /// `IPC.SESSION_GET_TOOL_RESULT_TOKENS`
    ///
    /// # Errors
    /// When the session's rows or its conversation cannot be read.
    pub async fn tool_result_tokens(
        &self,
        session_id: &str,
    ) -> Result<Option<IndexMap<String, Number>>, Failure> {
        let project_id = self.project_of(session_id);
        let metrics = &self.parts.metrics;
        metrics
            .tool_result_tokens(project_id.as_deref(), session_id)
            .await
    }

    /// `IPC.SESSION_GET_MESSAGE_TRAILS`
    #[must_use]
    pub fn message_trails(&self) -> IndexMap<String, Vec<AssistantMessageTrailEntry>> {
        self.parts.trails.snapshot()
    }

    /// `IPC.SESSION_QUEUE_SNAPSHOT`
    ///
    /// # Errors
    /// When a project's rows cannot be read.
    pub fn queue_snapshot(&self) -> Result<QueueSnapshot, Failure> {
        self.parts.queue.snapshot()
    }

    /// `IPC.TASK_RESOLVE_PR`: looks for the task's pull request now, whenever that was done last.
    ///
    /// # Errors
    /// When the task cannot be read or written. The other pages hear of the task then too.
    pub async fn resolve_pull_request(
        self: &Rc<Self>,
        sender: Option<SenderPage>,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<TaskResolvePrResult, Failure> {
        let project_id = self.project(project_id);
        let (links, announcer) = (&*self.parts.pull_requests, &self.parts.announcer);
        resolve_task_pull_request(links, announcer, sender, task_id, project_id.as_deref()).await
    }
}

/// [`AppSessions::summary`] of an app that has no sessions yet.
///
/// # Errors
/// When its rows cannot be read.
pub fn summary_of_task(
    repos: &ProjectRepos,
    project_id: Option<String>,
    task_id: &str,
) -> Result<Option<SessionSummary>, Failure> {
    let Some(project_id) = project_id else {
        return Ok(None);
    };
    let repos = repos.of(Some(&project_id))?;
    let merge = |groups: Vec<Vec<_>>| merge_tool_breakdowns(&groups);
    Ok(repos.sessions().get_summary_for_task(task_id, &merge)?)
}

/// [`AppSessions::summaries`] of an app that has no sessions yet.
///
/// # Errors
/// When the search worker is not there, or cannot read them.
pub async fn summaries_of_project(
    retrieval: &dyn RetrievalCalls,
    project_id: Option<String>,
) -> Result<IndexMap<String, SessionSummary>, Failure> {
    let Some(project_id) = project_id else {
        return Ok(IndexMap::new());
    };
    let asked = SessionSummaries { project_id };
    Ok(call(retrieval, &asked, CallTimeout::Interactive).await?)
}

/// `IPC.TASK_RESOLVE_PR` in a project, for an app that has no sessions too.
///
/// # Errors
/// When the task cannot be read or written. The other pages hear of the task then too.
pub async fn resolve_task_pull_request(
    links: &dyn SessionPullRequests,
    announcer: &TaskWriteAnnouncer,
    sender: Option<SenderPage>,
    task_id: &str,
    project_id: Option<&str>,
) -> Result<TaskResolvePrResult, Failure> {
    let Some(project_id) = project_id else {
        return Ok(TaskResolvePrResult {
            task: None,
            linked: false,
            reason: PRLinkStatus::ResolverUnavailable,
            message: Some("No project is open".to_owned()),
        });
    };
    let asked = LinkPrOptions {
        force: true,
        ..LinkPrOptions::for_task(Some(project_id), task_id, PrLookupCaller::Person)
    };
    let result = links.link(asked).await;
    let change = TaskBoardChange {
        change: BoardChange::TaskUpdated,
        ids: vec![task_id.to_owned()],
    };
    announcer.task_write(sender, Some(project_id), Some(&change));
    let result = result?;
    Ok(TaskResolvePrResult {
        task: result.task,
        linked: matches!(
            result.status,
            PRLinkStatus::Linked | PRLinkStatus::Unchanged
        ),
        reason: result.status,
        message: result.message,
    })
}

fn given(project_id: Option<&str>) -> Option<&str> {
    project_id.filter(|id| !id.is_empty())
}
